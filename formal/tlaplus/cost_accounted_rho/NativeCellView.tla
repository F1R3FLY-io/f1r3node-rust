--------------------------- MODULE NativeCellView ---------------------------
(***************************************************************************)
(* The replay cell view of the REV natives. Added by the ca-canary merge   *)
(* of 2026-11-25 (DR-139, step 5, recording format V4 and the cell view).  *)
(* This is the model-first check of section 9.8 of the recording-format    *)
(* design (lanes/I/recfmt-design.md, "REV natives in native replay"), with *)
(* finding V1 of its review (lanes/I/recfmt-review.md; decided in          *)
(* lanes/coordinator/recfmt-arbitration.md).                               *)
(*                                                                         *)
(* Stores. A store maps each channel to an entry. An entry is cached data, *)
(* or no entry, which reads as the history value at the pre-state R.       *)
(* - playStore is the HotStore of play (rspace++ hot_store.rs).            *)
(* - sessStore is the digest-keyed store of the replay session             *)
(*   (NativeHotStore, native_store.rs), which the view reads and writes.   *)
(* - hotShadow applies each operation of the view, in the order of the     *)
(*   view, with the semantics of the HotStore.                             *)
(* - ckpt and playCkpt are the checkpoints of the session and of play.     *)
(* - poolStore is a second store. Only the failing configuration           *)
(*   SeparateReplayStore writes it.                                        *)
(*                                                                         *)
(* Channels: the wallet channel and the reservation channel of the wallets *)
(* a and b, the journal channel and the marker channel. Operations:        *)
(* - get. A cold get stores the history value (hot_store.rs:620-634;       *)
(*   native_store.rs:304-336).                                             *)
(* - put prepends (hot_store.rs:643-662; native_store.rs:803-806).         *)
(* - remove at an index, after a bounds check (hot_store.rs:664-697;       *)
(*   native_store.rs:911-920).                                             *)
(* - clear removes from the last index down to 0 (reserve.rs:101-107,      *)
(*   journal.rs:171-177). rewrite removes the cells from the last index    *)
(*   down to 0 and puts the remainder cell (ops.rs:203-219).               *)
(*                                                                         *)
(* Runs. Each run is played, then replayed.                                *)
(* - A user run (mode "user") is the run of replay_one (design 9.1):       *)
(*   hold (casper v6/executor.rs:1324-1333), open_journal                  *)
(*   (journal.rs:179-188), the checkpoint, the natives, close_journal      *)
(*   (journal.rs:319-324) and release (executor.rs:1335-1343).             *)
(* - A system run (mode "system") runs with the journal closed: the        *)
(*   checkpoint, then the natives, which move the cells at the call.       *)
(* - An error run restores the checkpoint after the evaluation. The        *)
(*   session restores its store (native_session.rs:254-286); play reverts  *)
(*   its HotStore. No native task survives the evaluation (review V3).     *)
(*                                                                         *)
(* Natives. Each native n makes one move_rev (native.rs:633-660) of        *)
(* prog[n].amt from wallet prog[n].from to the other wallet:               *)
(* - kept (close_hold.rs:23-33; reserve.rs:42-55) reads the reservation    *)
(*   channel of the payer, with no stripe;                                 *)
(* - journal_open (journal.rs:190) reads the marker channel, with no       *)
(*   stripe;                                                               *)
(* - with the journal open, balance (ops.rs:88-92) reads the wallet        *)
(*   channel of the payer under its stripe, and journaled_transfer         *)
(*   (journal.rs:345-356) puts an entry on the journal channel when the    *)
(*   amount is at most the balance less the hold;                          *)
(* - with the journal closed, spend_keeping (ops.rs:114-133) reads and     *)
(*   rewrites the cells of the payer under its stripe, and deposit         *)
(*   (ops.rs:74-86) puts one cell on the receiver under its stripe.        *)
(*                                                                         *)
(* The view (design 9.1(a)). In replay each operation of a native warms    *)
(* the entry of the channel and then calls the store. With a cached entry  *)
(* the operation completes in one step. With no entry it takes two steps:  *)
(* the read guard misses, and then the warm step takes the write guard.    *)
(* The fix of V1: the warm step checks the key again under the write guard *)
(* and keeps an entry that is already present. Today's cold fill inserts   *)
(* with insert_new (native_index.rs:86-104), which fails with              *)
(* BugFoundError for a present key; the publication guard then makes the   *)
(* session invalid, and the replay ends as Differs.                        *)
(*                                                                         *)
(* Locks. The WALLET_LOCKS stripes (ops.rs:40-43, :174-179), one stripe    *)
(* for each wallet. Play takes the same stripes. The view takes no other   *)
(* lock (design 9.5): the shared side of the gate does not wait, and a     *)
(* shard lock is held only inside one step.                                *)
(*                                                                         *)
(* Scope. Two wallets: a holds two cells of 1, b holds one cell of 2.      *)
(* Each native moves 1 or 2. A user run holds 0 or 1 on each wallet. The   *)
(* moves of a system run leave one wallet and fit its balance, so their    *)
(* outcomes and the final cells do not depend on the order of the          *)
(* natives. Outside this scope the cells of the close depend on the order  *)
(* of its moves (lane K, phase H): two moves out of one wallet that do not *)
(* fit (open question 7 of the design), and two moves in opposite          *)
(* directions, because a spend rewrites the cells of its payer into one    *)
(* remainder cell before or after a deposit into the same wallet.          *)
(*                                                                         *)
(* Invariants:                                                             *)
(*   ReplayCellsMatchPlay      A replay with no evaluation error that      *)
(*                             completes gives each native the outcome of  *)
(*                             play, closes the journal with the entries   *)
(*                             of play, and leaves the cells of play on    *)
(*                             each channel (as bags: the history encoding *)
(*                             sorts the datums, serializers.rs:18-26).    *)
(*   CellOrderMatchesPlay      The session store equals hotShadow: each    *)
(*                             operation of the view has the effect of the *)
(*                             HotStore operation, in order.               *)
(*   RestoreUndoesCells        After a restore, the session store equals   *)
(*                             the checkpoint.                             *)
(*   NoCrossWalletWait         A native waits only while another native    *)
(*                             holds the stripe of the wallet that the     *)
(*                             waiting native accesses.                    *)
(*   ConcurrentFirstReadsAgree The session stays valid, and natives that   *)
(*                             read the same reservation channel or the    *)
(*                             marker channel read the same data.          *)
(*                                                                         *)
(* Failing configurations (Defect), each for one target:                   *)
(*   SeparateReplayStore  Replay's hold and release write a store other    *)
(*                        than the session: the cells of the pooled        *)
(*                        runtime (design 9.7, NC                          *)
(*                        replay_one_with_pooled_runtime_cells_differs).   *)
(*                        Refutes ReplayCellsMatchPlay.                    *)
(*   AppendView           The put of the view appends. Refutes             *)
(*                        CellOrderMatchesPlay.                            *)
(*   RestoreSkipsCells    The restore keeps the cells: the view writes a   *)
(*                        map that the snapshot does not cover. Refutes    *)
(*                        RestoreUndoesCells.                              *)
(*   GlobalViewLock       The view takes one lock for each operation, from *)
(*                        the read-guard miss to the warm step. Refutes    *)
(*                        NoCrossWalletWait.                               *)
(*   NonIdempotentWarm    Today's cold fill (V1). Refutes                  *)
(*                        ConcurrentFirstReadsAgree.                       *)
(*                                                                         *)
(* Each failing configuration refutes only its target. For this,           *)
(* ReplayCellsMatchPlay covers the runs with no evaluation error, and      *)
(* RestoreUndoesCells covers the restore of an error run. hotShadow takes  *)
(* the state of the session at a restore, because RestoreUndoesCells       *)
(* checks the restore. A session that is not valid ends the replay as      *)
(* Differs, which ConcurrentFirstReadsAgree reports.                       *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets, TLC

CONSTANTS Natives, Defect

Defects == {"None", "SeparateReplayStore", "AppendView",
            "RestoreSkipsCells", "GlobalViewLock", "NonIdempotentWarm"}

ASSUME Defect \in Defects
ASSUME Natives # {}

Wallets == {"a", "b"}
Other(w) == IF w = "a" THEN "b" ELSE "a"
Amounts == {1, 2}
Holds == {0, 1}
Free == "free"

WalletCh(w) == <<"wallet", w>>
ResCh(w) == <<"reservation", w>>
JournalCh == <<"journal", "-">>
MarkerCh == <<"marker", "-">>
NoCh == <<"none", "-">>
Channels == {WalletCh(w) : w \in Wallets} \cup {ResCh(w) : w \in Wallets}
              \cup {JournalCh, MarkerCh}

(* A datum is a 4-tuple: kind, payer, receiver, amount. *)
Cell(x) == <<"cell", "-", "-", x>>
Reserved(x) == <<"reserved", "-", "-", x>>
Entry(f, t, x) == <<"entry", f, t, x>>
Mark == <<"mark", "-", "-", 0>>

(* The history at the pre-state R. *)
Hist(ch) ==
  CASE ch = WalletCh("a") -> <<Cell(1), Cell(1)>>
    [] ch = WalletCh("b") -> <<Cell(2)>>
    [] OTHER -> <<>>

Cold == [cached |-> FALSE, data |-> <<>>]
Cached(d) == [cached |-> TRUE, data |-> d]
EmptyStore == [ch \in Channels |-> Cold]

(* The data that a store gives for a channel. *)
Eff(s, ch) == IF s[ch].cached THEN s[ch].data ELSE Hist(ch)

RECURSIVE SumAmounts(_)
SumAmounts(seq) ==
  IF seq = <<>> THEN 0 ELSE Head(seq)[4] + SumAmounts(Tail(seq))

(* reservation (reserve.rs:42-55): no datum is a hold of 0. *)
HeldIn(seq) == IF seq = <<>> THEN 0 ELSE Head(seq)[4]

Monus(x, y) == IF x >= y THEN x - y ELSE 0

(* remove_datum at the 0-based index i: the bounds hold at every call. *)
RemoveAt(seq, i) == SubSeq(seq, 1, i) \o SubSeq(seq, i + 2, Len(seq))

(* The removals of clear and rewrite: indices k - 1 down to 0. *)
RECURSIVE RemoveDownFrom(_, _)
RemoveDownFrom(seq, k) ==
  IF k = 0 THEN seq ELSE RemoveDownFrom(RemoveAt(seq, k - 1), k - 1)

(* The put of the HotStore prepends. The put of the AppendView defect     *)
(* appends.                                                               *)
PutSeq(seq, d, append) == IF append THEN Append(seq, d) ELSE <<d>> \o seq

GetOp(ch) == [ch |-> ch, kind |-> "get", d |-> Mark, rem |-> 0]
PutOp(ch, d) == [ch |-> ch, kind |-> "put", d |-> d, rem |-> 0]
ClearOp(ch) == [ch |-> ch, kind |-> "clear", d |-> Mark, rem |-> 0]
RewriteOp(ch, r) == [ch |-> ch, kind |-> "rewrite", d |-> Mark, rem |-> r]

(* One operation on a store. A cold entry is warmed with the history      *)
(* value first; a cached entry is kept.                                   *)
OpData(base, op, append) ==
  CASE op.kind = "get" -> base
    [] op.kind = "put" -> PutSeq(base, op.d, append)
    [] op.kind = "clear" -> RemoveDownFrom(base, Len(base))
    [] op.kind = "rewrite" ->
         LET r == RemoveDownFrom(base, Len(base)) IN
         IF op.rem > 0 THEN PutSeq(r, Cell(op.rem), append) ELSE r

Apply(s, op, append) ==
  [s EXCEPT ![op.ch] = Cached(OpData(Eff(s, op.ch), op, append))]

RECURSIVE ApplyAll(_, _, _)
ApplyAll(s, ops, append) ==
  IF ops = <<>> THEN s ELSE ApplyAll(Apply(s, Head(ops), append), Tail(ops), append)

AppendDefect == Defect = "AppendView"

(* Bags of datums, for the comparison of the final cells. *)
BagOf(seq) ==
  [d \in {seq[i] : i \in 1..Len(seq)} |->
     Cardinality({i \in 1..Len(seq) : seq[i] = d})]

VARIABLES
  mode,         \* "user" or "system"
  prog,         \* [n |-> [from, amt]]
  held,         \* the hold of each wallet in a user run
  errRun,       \* the evaluation fails, in play and in replay
  exec,         \* "play", "replay", "done" or "differs"
  stage,        \* "hold", "open", "ckpt", "eval", "close", "release", "end"
  pc,           \* the step of each native
  fillCh,       \* the channel of a pending warm step (replay), or NoCh
  rd,           \* the values that each native read
  stripe,       \* the holder of the stripe of each wallet
  viewLock,     \* the holder of the lock of GlobalViewLock
  playStore, playCkpt,
  sessStore, ckpt, hotShadow, poolStore,
  sessValid,    \* the replay session is valid
  out,          \* the outcome of each native in this execution
  playOut,      \* the outcomes of play
  entries,      \* the journal data that close_journal took
  playEntries,  \* the entries of play
  justRestored  \* the last step restored the session

vars == <<mode, prog, held, errRun, exec, stage, pc, fillCh, rd, stripe,
          viewLock, playStore, playCkpt, sessStore, ckpt, hotShadow,
          poolStore, sessValid, out, playOut, entries, playEntries,
          justRestored>>

NoRead == [k |-> 0, kr |-> FALSE, op |-> FALSE, opr |-> FALSE, b |-> 0]
NoOutcomes == [n \in Natives |-> "none"]
Steps == {"kept", "jopen", "bal", "rec", "spend", "rewrite", "dep"}
PcValues == Steps \cup {"done", "aborted"}

RECURSIVE SumOver(_, _)
SumOver(p, S) ==
  IF S = {} THEN 0
  ELSE LET n == CHOOSE x \in S : TRUE IN p[n].amt + SumOver(p, S \ {n})

(* The scope of a system run: one payer, and the moves fit. *)
SystemScope(p) ==
  /\ \A n, m \in Natives : p[n].from = p[m].from
  /\ \A n \in Natives :
       SumOver(p, Natives) <= SumAmounts(Hist(WalletCh(p[n].from)))

FirstStage(md) == IF md = "user" THEN "hold" ELSE "ckpt"

Init ==
  /\ mode \in {"user", "system"}
  /\ prog \in [Natives -> [from : Wallets, amt : Amounts]]
  /\ held \in [Wallets -> Holds]
  /\ mode = "system" => /\ held = [w \in Wallets |-> 0]
                        /\ SystemScope(prog)
  /\ errRun \in BOOLEAN
  /\ exec = "play"
  /\ stage = FirstStage(mode)
  /\ pc = [n \in Natives |-> "kept"]
  /\ fillCh = [n \in Natives |-> NoCh]
  /\ rd = [n \in Natives |-> NoRead]
  /\ stripe = [w \in Wallets |-> Free]
  /\ viewLock = Free
  /\ playStore = EmptyStore
  /\ playCkpt = EmptyStore
  /\ sessStore = EmptyStore
  /\ ckpt = EmptyStore
  /\ hotShadow = EmptyStore
  /\ poolStore = EmptyStore
  /\ sessValid = TRUE
  /\ out = NoOutcomes
  /\ playOut = NoOutcomes
  /\ entries = <<>>
  /\ playEntries = <<>>
  /\ justRestored = FALSE

(***************************************************************************)
(* The steps of the executor. No native runs during them.                 *)
(***************************************************************************)

HeldWallets == {w \in Wallets : held[w] > 0}

(* set_reservation (reserve.rs:57-99) for each held wallet: clear, then   *)
(* put the reservation. The wallets are written in a fixed order.         *)
HoldOps ==
  IF held["a"] > 0 /\ held["b"] > 0
  THEN <<ClearOp(ResCh("a")), PutOp(ResCh("a"), Reserved(held["a"])),
         ClearOp(ResCh("b")), PutOp(ResCh("b"), Reserved(held["b"]))>>
  ELSE IF held["a"] > 0
  THEN <<ClearOp(ResCh("a")), PutOp(ResCh("a"), Reserved(held["a"]))>>
  ELSE IF held["b"] > 0
  THEN <<ClearOp(ResCh("b")), PutOp(ResCh("b"), Reserved(held["b"]))>>
  ELSE <<>>

ReleaseOps ==
  IF held["a"] > 0 /\ held["b"] > 0
  THEN <<ClearOp(ResCh("a")), ClearOp(ResCh("b"))>>
  ELSE IF held["a"] > 0 THEN <<ClearOp(ResCh("a"))>>
  ELSE IF held["b"] > 0 THEN <<ClearOp(ResCh("b"))>>
  ELSE <<>>

OpenOps == <<ClearOp(JournalCh), ClearOp(MarkerCh), PutOp(MarkerCh, Mark)>>

CloseOps == <<ClearOp(JournalCh), ClearOp(MarkerCh)>>

(* An executor step writes play's store in play. In replay it writes the  *)
(* session through the view, and hotShadow with the HotStore. The hold    *)
(* and the release of SeparateReplayStore write poolStore.                *)
ExecWrite(ops, toPool) ==
  IF exec = "play"
  THEN /\ playStore' = ApplyAll(playStore, ops, FALSE)
       /\ UNCHANGED <<sessStore, hotShadow, poolStore>>
  ELSE IF toPool /\ Defect = "SeparateReplayStore"
  THEN /\ poolStore' = ApplyAll(poolStore, ops, FALSE)
       /\ UNCHANGED <<playStore, sessStore, hotShadow>>
  ELSE /\ sessStore' = ApplyAll(sessStore, ops, AppendDefect)
       /\ hotShadow' = ApplyAll(hotShadow, ops, FALSE)
       /\ UNCHANGED <<playStore, poolStore>>

ExecFrame ==
  UNCHANGED <<mode, prog, held, errRun, exec, pc, fillCh, rd, stripe,
              viewLock, playCkpt, ckpt, sessValid, out, playOut,
              playEntries>>

Hold ==
  /\ exec \in {"play", "replay"} /\ stage = "hold"
  /\ ExecWrite(HoldOps, TRUE)
  /\ stage' = "open"
  /\ entries' = entries
  /\ justRestored' = FALSE
  /\ ExecFrame

Open ==
  /\ exec \in {"play", "replay"} /\ stage = "open"
  /\ ExecWrite(OpenOps, FALSE)
  /\ stage' = "ckpt"
  /\ entries' = entries
  /\ justRestored' = FALSE
  /\ ExecFrame

Checkpoint ==
  /\ exec \in {"play", "replay"} /\ stage = "ckpt"
  /\ IF exec = "play"
     THEN playCkpt' = playStore /\ ckpt' = ckpt
     ELSE ckpt' = sessStore /\ playCkpt' = playCkpt
  /\ stage' = "eval"
  /\ justRestored' = FALSE
  /\ UNCHANGED <<mode, prog, held, errRun, exec, pc, fillCh, rd, stripe,
                 viewLock, playStore, sessStore, hotShadow, poolStore,
                 sessValid, out, playOut, entries, playEntries>>

AfterEval == IF mode = "user" THEN "close" ELSE "end"

EvalDone ==
  /\ exec \in {"play", "replay"} /\ stage = "eval"
  /\ ~errRun
  /\ \A n \in Natives : pc[n] = "done"
  /\ stage' = AfterEval
  /\ justRestored' = FALSE
  /\ UNCHANGED <<mode, prog, held, errRun, exec, pc, fillCh, rd, stripe,
                 viewLock, playStore, playCkpt, sessStore, ckpt, hotShadow,
                 poolStore, sessValid, out, playOut, entries, playEntries>>

(* An error run: the evaluation fails when no native is in flight. A      *)
(* native that has not started never runs. The checkpoint is restored.    *)
NotStarted(n) == pc[n] = "kept" /\ fillCh[n] = NoCh

Fail ==
  /\ exec \in {"play", "replay"} /\ stage = "eval"
  /\ errRun
  /\ \A n \in Natives : NotStarted(n) \/ pc[n] = "done"
  /\ pc' = [n \in Natives |-> IF NotStarted(n) THEN "aborted" ELSE pc[n]]
  /\ IF exec = "play"
     THEN /\ playStore' = playCkpt
          /\ UNCHANGED <<sessStore, hotShadow>>
          /\ justRestored' = FALSE
     ELSE /\ sessStore' = IF Defect = "RestoreSkipsCells"
                          THEN sessStore ELSE ckpt
          /\ hotShadow' = sessStore'
          /\ playStore' = playStore
          /\ justRestored' = TRUE
  /\ stage' = AfterEval
  /\ UNCHANGED <<mode, prog, held, errRun, exec, fillCh, rd, stripe,
                 viewLock, playCkpt, ckpt, poolStore, sessValid, out,
                 playOut, entries, playEntries>>

Close ==
  /\ exec \in {"play", "replay"} /\ stage = "close"
  /\ entries' = Eff(IF exec = "play" THEN playStore ELSE sessStore, JournalCh)
  /\ ExecWrite(CloseOps, FALSE)
  /\ stage' = "release"
  /\ justRestored' = FALSE
  /\ ExecFrame

Release ==
  /\ exec \in {"play", "replay"} /\ stage = "release"
  /\ ExecWrite(ReleaseOps, TRUE)
  /\ stage' = "end"
  /\ entries' = entries
  /\ justRestored' = FALSE
  /\ ExecFrame

(* The end of play starts the replay; the end of the replay ends the run. *)
EndExecution ==
  /\ stage = "end"
  /\ \/ /\ exec = "play"
        /\ exec' = "replay"
        /\ stage' = FirstStage(mode)
        /\ pc' = [n \in Natives |-> "kept"]
        /\ fillCh' = [n \in Natives |-> NoCh]
        /\ rd' = [n \in Natives |-> NoRead]
        /\ stripe' = [w \in Wallets |-> Free]
        /\ viewLock' = Free
        /\ out' = NoOutcomes
        /\ playOut' = out
        /\ entries' = <<>>
        /\ playEntries' = entries
     \/ /\ exec = "replay"
        /\ exec' = "done"
        /\ UNCHANGED <<stage, pc, fillCh, rd, stripe, viewLock, out,
                       playOut, entries, playEntries>>
  /\ justRestored' = FALSE
  /\ UNCHANGED <<mode, prog, held, errRun, playStore, playCkpt, sessStore,
                 ckpt, hotShadow, poolStore, sessValid>>

(***************************************************************************)
(* The natives.                                                            *)
(***************************************************************************)

Payer(n) == prog[n].from
Receiver(n) == Other(prog[n].from)

(* The operation of the step of n. *)
OpOf(n) ==
  CASE pc[n] = "kept" -> GetOp(ResCh(Payer(n)))
    [] pc[n] = "jopen" -> GetOp(MarkerCh)
    [] pc[n] = "bal" -> GetOp(WalletCh(Payer(n)))
    [] pc[n] = "rec" ->
         PutOp(JournalCh, Entry(Payer(n), Receiver(n), prog[n].amt))
    [] pc[n] = "spend" -> GetOp(WalletCh(Payer(n)))
    [] pc[n] = "rewrite" ->
         RewriteOp(WalletCh(Payer(n)), rd[n].b - prog[n].amt)
    [] pc[n] = "dep" -> PutOp(WalletCh(Receiver(n)), Cell(prog[n].amt))

(* The stripe that the step of n takes, or Free. *)
TakesStripe(n) ==
  CASE pc[n] \in {"bal", "spend"} -> Payer(n)
    [] pc[n] = "dep" -> Receiver(n)
    [] OTHER -> Free

(* journaled_transfer: the amount is at most the balance less the hold.   *)
RecFits(n) == prog[n].amt <= Monus(rd[n].b, rd[n].k)

(* spend_keeping: the remainder covers the hold.                          *)
SpendFits(n, b) == b >= prog[n].amt /\ b - prog[n].amt >= rd[n].k

(* The updates when the operation of n completes. v is the data that the  *)
(* operation read; st is the stripe map with the stripe of the step taken.*)
Finish(n, v, st) ==
  CASE pc[n] = "kept" ->
         /\ rd' = [rd EXCEPT ![n].k = HeldIn(v), ![n].kr = TRUE]
         /\ pc' = [pc EXCEPT ![n] = "jopen"]
         /\ stripe' = st
         /\ out' = out
    [] pc[n] = "jopen" ->
         /\ rd' = [rd EXCEPT ![n].op = (v # <<>>), ![n].opr = TRUE]
         /\ pc' = [pc EXCEPT ![n] = IF v # <<>> THEN "bal" ELSE "spend"]
         /\ stripe' = st
         /\ out' = out
    [] pc[n] = "bal" ->
         /\ rd' = [rd EXCEPT ![n].b = SumAmounts(v)]
         /\ pc' = [pc EXCEPT ![n] = "rec"]
         /\ stripe' = [st EXCEPT ![Payer(n)] = Free]
         /\ out' = out
    [] pc[n] = "rec" ->
         /\ rd' = rd
         /\ pc' = [pc EXCEPT ![n] = "done"]
         /\ stripe' = st
         /\ out' = [out EXCEPT ![n] = "ok"]
    [] pc[n] = "spend" ->
         /\ rd' = [rd EXCEPT ![n].b = SumAmounts(v)]
         /\ IF SpendFits(n, SumAmounts(v))
            THEN /\ pc' = [pc EXCEPT ![n] = "rewrite"]
                 /\ stripe' = st
                 /\ out' = out
            ELSE /\ pc' = [pc EXCEPT ![n] = "done"]
                 /\ stripe' = [st EXCEPT ![Payer(n)] = Free]
                 /\ out' = [out EXCEPT ![n] = "refused"]
    [] pc[n] = "rewrite" ->
         /\ rd' = rd
         /\ pc' = [pc EXCEPT ![n] = "dep"]
         /\ stripe' = [st EXCEPT ![Payer(n)] = Free]
         /\ out' = out
    [] pc[n] = "dep" ->
         /\ rd' = rd
         /\ pc' = [pc EXCEPT ![n] = "done"]
         /\ stripe' = [st EXCEPT ![Receiver(n)] = Free]
         /\ out' = [out EXCEPT ![n] = "ok"]

TakeStripe(n) ==
  IF TakesStripe(n) = Free THEN stripe
  ELSE [stripe EXCEPT ![TakesStripe(n)] = n]

StripeFree(n) ==
  IF TakesStripe(n) = Free THEN TRUE ELSE stripe[TakesStripe(n)] = Free

(* A refused journaled move writes nothing (journal.rs:331-343).          *)
RecRefused(n) ==
  /\ exec \in {"play", "replay"} /\ stage = "eval" /\ sessValid
  /\ pc[n] = "rec" /\ fillCh[n] = NoCh
  /\ ~RecFits(n)
  /\ pc' = [pc EXCEPT ![n] = "done"]
  /\ out' = [out EXCEPT ![n] = "refused"]
  /\ justRestored' = FALSE
  /\ UNCHANGED <<mode, prog, held, errRun, exec, stage, fillCh, rd, stripe,
                 viewLock, playStore, playCkpt, sessStore, ckpt, hotShadow,
                 poolStore, sessValid, playOut, entries, playEntries>>

(* Play: each HotStore operation is one step. A cold get of the HotStore  *)
(* inserts the history value (hot_store.rs:620-634); the model has no     *)
(* write to a channel that a native reads with no stripe while the        *)
(* natives run, so this insert is one step.                               *)
PlayStep(n) ==
  /\ exec = "play" /\ stage = "eval"
  /\ pc[n] \in Steps
  /\ pc[n] = "rec" => RecFits(n)
  /\ StripeFree(n)
  /\ playStore' = Apply(playStore, OpOf(n), FALSE)
  /\ Finish(n, Eff(playStore, OpOf(n).ch), TakeStripe(n))
  /\ justRestored' = FALSE
  /\ UNCHANGED <<mode, prog, held, errRun, exec, stage, fillCh, viewLock,
                 playCkpt, sessStore, ckpt, hotShadow, poolStore, sessValid,
                 playOut, entries, playEntries>>

ViewLockFree == Defect = "GlobalViewLock" => viewLock = Free

(* Replay: the first step of an operation of the view. *)
ViewStart(n) ==
  /\ exec = "replay" /\ stage = "eval" /\ sessValid
  /\ pc[n] \in Steps /\ fillCh[n] = NoCh
  /\ pc[n] = "rec" => RecFits(n)
  /\ StripeFree(n)
  /\ ViewLockFree
  /\ LET op == OpOf(n) IN
     IF sessStore[op.ch].cached
     THEN /\ sessStore' = Apply(sessStore, op, AppendDefect)
          /\ hotShadow' = Apply(hotShadow, op, FALSE)
          /\ Finish(n, Eff(sessStore, op.ch), TakeStripe(n))
          /\ UNCHANGED <<fillCh, viewLock>>
     ELSE /\ fillCh' = [fillCh EXCEPT ![n] = op.ch]
          /\ viewLock' = IF Defect = "GlobalViewLock" THEN n ELSE viewLock
          /\ stripe' = TakeStripe(n)
          /\ UNCHANGED <<sessStore, hotShadow, rd, pc, out>>
  /\ justRestored' = FALSE
  /\ UNCHANGED <<mode, prog, held, errRun, exec, stage, playStore,
                 playCkpt, ckpt, poolStore, sessValid, playOut, entries,
                 playEntries>>

(* Replay: the warm step after a miss takes the write guard. *)
ViewWarm(n) ==
  /\ exec = "replay" /\ stage = "eval" /\ sessValid
  /\ fillCh[n] # NoCh
  /\ LET op == OpOf(n) IN
     IF Defect = "NonIdempotentWarm" /\ sessStore[op.ch].cached
     THEN \* insert_new finds the key: BugFoundError, and the session is
          \* no longer valid.
          /\ sessValid' = FALSE
          /\ exec' = "differs"
          /\ UNCHANGED <<sessStore, hotShadow, fillCh, viewLock, stripe, rd,
                         pc, out>>
     ELSE \* The fixed warm step keeps a present entry or inserts the
          \* history value; then the store runs the operation.
          /\ sessStore' = Apply(sessStore, op, AppendDefect)
          /\ hotShadow' = Apply(hotShadow, op, FALSE)
          /\ Finish(n, Eff(sessStore, op.ch), stripe)
          /\ fillCh' = [fillCh EXCEPT ![n] = NoCh]
          /\ viewLock' = IF viewLock = n THEN Free ELSE viewLock
          /\ UNCHANGED <<sessValid, exec>>
  /\ justRestored' = FALSE
  /\ UNCHANGED <<mode, prog, held, errRun, stage, playStore, playCkpt, ckpt,
                 poolStore, playOut, entries, playEntries>>

Next ==
  \/ Hold \/ Open \/ Checkpoint \/ EvalDone \/ Fail \/ Close \/ Release
  \/ EndExecution
  \/ \E n \in Natives : RecRefused(n) \/ PlayStep(n) \/ ViewStart(n)
                        \/ ViewWarm(n)

Spec == Init /\ [][Next]_vars

(***************************************************************************)
(* Invariants.                                                             *)
(***************************************************************************)

Datums == {Cell(x) : x \in 0..4} \cup {Reserved(x) : x \in Holds}
            \cup {Entry(f, Other(f), x) : f \in Wallets, x \in Amounts}
            \cup {Mark}
Entries == [cached : BOOLEAN, data : Seq(Datums)]

TypeOK ==
  /\ mode \in {"user", "system"}
  /\ prog \in [Natives -> [from : Wallets, amt : Amounts]]
  /\ held \in [Wallets -> Holds]
  /\ errRun \in BOOLEAN
  /\ exec \in {"play", "replay", "done", "differs"}
  /\ stage \in {"hold", "open", "ckpt", "eval", "close", "release", "end"}
  /\ pc \in [Natives -> PcValues]
  /\ fillCh \in [Natives -> Channels \cup {NoCh}]
  /\ stripe \in [Wallets -> Natives \cup {Free}]
  /\ viewLock \in Natives \cup {Free}
  /\ rd \in [Natives -> [k : Holds, kr : BOOLEAN, op : BOOLEAN,
                          opr : BOOLEAN, b : 0..4]]
  /\ playStore \in [Channels -> Entries]
  /\ playCkpt \in [Channels -> Entries]
  /\ sessStore \in [Channels -> Entries]
  /\ ckpt \in [Channels -> Entries]
  /\ hotShadow \in [Channels -> Entries]
  /\ poolStore \in [Channels -> Entries]
  /\ entries \in Seq(Datums)
  /\ playEntries \in Seq(Datums)
  /\ sessValid \in BOOLEAN
  /\ out \in [Natives -> {"none", "ok", "refused"}]
  /\ playOut \in [Natives -> {"none", "ok", "refused"}]
  /\ justRestored \in BOOLEAN

ReplayCellsMatchPlay ==
  (exec = "done" /\ ~errRun) =>
    /\ out = playOut
    /\ BagOf(entries) = BagOf(playEntries)
    /\ \A ch \in Channels :
         BagOf(Eff(sessStore, ch)) = BagOf(Eff(playStore, ch))

CellOrderMatchesPlay == sessStore = hotShadow

RestoreUndoesCells == justRestored => sessStore = ckpt

(* Another native holds the stripe that the step of n takes: the other    *)
(* native accesses the same wallet.                                       *)
StripeBusy(n) ==
  TakesStripe(n) # Free /\ stripe[TakesStripe(n)] \notin {Free, n}

(* n is at the first step of an operation of the view. *)
ReadyForView(n) ==
  /\ exec = "replay" /\ stage = "eval" /\ sessValid
  /\ pc[n] \in Steps /\ fillCh[n] = NoCh
  /\ pc[n] = "rec" => RecFits(n)

(* A native that is ready can take its step unless another native holds  *)
(* the stripe of the wallet that the step accesses.                       *)
NoCrossWalletWait ==
  \A n \in Natives :
    (ReadyForView(n) /\ ~StripeBusy(n)) => ENABLED ViewStart(n)

ConcurrentFirstReadsAgree ==
  /\ sessValid
  /\ exec = "replay" =>
       \A n, m \in Natives :
         /\ (rd[n].kr /\ rd[m].kr /\ Payer(n) = Payer(m)) => rd[n].k = rd[m].k
         /\ (rd[n].opr /\ rd[m].opr) => rd[n].op = rd[m].op

=============================================================================
