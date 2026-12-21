# Q-00: the ten strongest suspects in the reducer and RSpace, ranked

Session Q, 2026-12-20. Base: `f1r3lang-ca/integration` at `6b5996f4`.

**Every suspect here is read, not run.** A later session on 2026-12-20
merged `f1r3lang-ca/opt-P` at `fbc77e9e` (Session P's counter API, commit
`5f5a4804`), added counter call sites in `rspace++` and in `reduce.rs`, and
applied the manager's rulings on suspects 2, 3, 5, 7 and 9. A third pass
merged opt-P at `7e9cd2b6` (workloads W1 to W7) and ran them with the
counters on; suspects 1, 2 and 4 now say what was counted and what is still
only read. The ranking is by the work per COMM that the code path shows, and
it can change as counts arrive. Each suspect becomes its own file `Q-nn.md`
when it has a count. [Q-01](Q-01.md) is a finding about what is charged, not
a suspect. [Q-02](Q-02.md) is the measured cause of Session R's growth with
term depth.

This log cites no Glossary anchors. The STE Check and the reference checker
were not run.

Risk classes: 1, no observable change; 2, changes what is charged; 3, changes
stored bytes or the state root. The class of each proposal is stated with it.
Suspect 9's part (c) is class 2 by ruling. Suspect 3 is Session S's.

## Ranked

### 1. A send's search matches every stored datum again, and clones it

- **Where.** `rspace++/src/rspace/space_matcher.rs`,
  `extract_data_candidates_using` and `dfs_over_matches`; called for each
  waiting receive from `extract_first_match`.
- **Counted, and it shows nothing for this suspect yet.** In Session P's
  workloads at `7e9cd2b6` no receive of the deploy fires (see "Counts"), so
  nothing is ever taken off a channel. W1 and W5 have one datum for each
  receive. W4 and W6 put n sends and n receives on one channel, and their
  matcher calls are 2n² and 3n². Traced with temporary prints at size 4:
  the n sends arrive first and wait; each receive then probes all n data and
  calls `check_commit` on all n, and each call is refused. That is the
  product of the candidates under a refusal. It is not evidence of waste,
  and the earlier sentence that called it the shape this suspect predicts is
  withdrawn. Datum clones have no counter until Session P's lands.
- **Still read, not counted.** In play a send must be used by the COMM it
  starts (`send_must_be_used`, ruling R-1). The search still matches each
  bind's pattern against every datum on the bind's channel, and for each
  datum that matches it clones the whole datum (`removed_datum:
  datum.a.clone()`) and its event. The depth-first search then walks every
  combination and asks at the leaf whether the arriving datum is in it.
- **Workload asked for.** One channel with n stored data and one waiting
  receive that takes one of them, at n of 1, 8 and 64, so that the probes
  and clones for one send can be read against n.
- **Proposed.** Fix the arriving datum in each bind on its channel in turn,
  and match stored data only for the other binds. Clone a datum only for the
  chosen candidate.
- **Gains.** Any channel where data and receives wait together: joins,
  guarded receives, persistent receives. Linear in the backlog for each send.
- **Counter needed.** Pattern-match calls and datum clones per send.

### 2. A guard is decided twice for the same candidate

- **Where.** `rspace++/src/rspace/guard_pass.rs`, `pass`; then
  `Matcher::check_commit` in `rholang/src/rust/interpreter/matcher/match.rs`,
  called from the search.
- **Counted.** On W5 and W2 every guarded receive that arrives at one
  candidate has 2 guard decisions and 1 guard charge: `guard_eval` is 2 at
  size 1, 16 at 8, 64 at 32 and 128 at 64. It also has 3 matcher calls where
  a receive of W1 has 2. Traced with temporary prints on W2 at size 1, in
  order: the pass probes the pattern once and decides the guard once
  (`Holds`); the search probes the pattern once and calls `check_commit`
  once, which decides the guard again. So the split is one decision by the
  pass and one by the search for each candidate. Session P's two counters
  will give the same split without prints.
- **Correction.** An earlier version of this entry said "guarded COMM". No
  COMM happens in these workloads (see "Counts"). The count is for each
  guarded arrival with one candidate. On W6 the decisions are 2n² (2, 32,
  512) because each of n receives has n candidates, each decided by the
  pass and by the search, and none is taken.
- **Proposed.** Keep the pass's verdicts for the search of the same arrival,
  where the pass decided the candidate. The search decides for itself any
  candidate the pass did not decide.
- **Ruling.** The pass discards its verdicts by design (W-2). Keeping a
  verdict is class 1 only if the same work is charged to the same payer in
  the same order.
- **Shown by reading: the charges do not move.** An arrival makes its
  charges in this order.
  1. The pass. For a receive, one pass; for a send, one pass for each waiting
     receive with a charged guard, group by group. Each pass ends in
     `guard_settle`, which calls `guard::charge` once with the pass's total.
     That holds phlo on the guard payer's wallet (`payer_record`, then
     `MembraneMeter::hold`) and adds the work to the COMM ledger.
  2. The search charge, `search_charge::charge`, to the running deploy. It
     is `SearchWork::of` and `SearchWork::of_guard`, computed from data
     counts, data sizes, pattern sizes and the guard's size. It is made
     before the search and does not depend on how many guards the search
     decides.
  3. The search. `check_commit` calls `guard_holds`, which calls the same
     `decide` function as the pass with the budget `guard::unlimited()`, and
     drops the cost. It then calls `seal::admits_comm`. Neither call charges,
     holds or logs.

  A kept verdict removes work only from step 3. Steps 1 and 2 are not
  touched, so the amounts, the payers and the order stay as they are. Replay
  does not search; it recomputes steps 1 and 2 from the log, so replay does
  not change.
- **Shown by reading: where a kept verdict exists, and where it does not.**
  - W-2's discard is the starved case: the budget ran out, or the seal could
    not cover the charge. A starved receive is stored with its mark and the
    search does not try it (`admits_waiting`). So a kept verdict is used only
    after a pass that ran to its end and was paid.
  - The pass does not run for a reissue (`GuardBudget::NotAnArrival`) or for
    a guard that is not charged (`guard::charges` is false). The search
    decides those candidates as today.
  - The pass never lets two binds on one channel take the same datum. The
    search lets them take the same persistent datum. The pass has no verdict
    for such a candidate, and the search decides it as today. See "Found
    while reading" below.
  - `admits_comm` is not part of the pass. The search still calls it for
    every candidate.
- **Not shown.** The kept verdict must equal the verdict under an unlimited
  budget. For an expression guard it does: `Schedule::work` only stops the
  evaluation, and no site in `rho-pure-eval` catches the stop, so a run that
  ended inside its budget took the same steps as an unbounded run. For a
  where-condition the verdict comes from the generated logic's checker
  (`Checker::check` in the mettail crates), which this session did not read.
  Session S must confirm that a verdict the checker reaches inside a budget
  is the verdict it reaches with `i64::MAX`. Until then the proposal is
  class 1 for expression guards only.
- **Gains.** Every guarded receive; largest for where-conditions, whose check
  runs the generated logic's checker.
- **Counter.** `GuardEval` counts the decisions of the pass and of the search
  together. The split by pass and search needs a second counter (see
  "Counters").

### 3. Dropped: each where-condition check copies the whole stored theory

By ruling this suspect is Session S's. See suspect 6 of
`findings/S-00-suspects.md` on branch `f1r3lang-ca/opt-S` (`1b201b0f`). The
file is not on this branch. The numbers of the suspects below are kept.

### 4. The same term is walked many times in one operation

- **Where.** `rholang/src/rust/interpreter/storage/charging_rspace.rs`
  (`consume`, `produce`, `handle_result`); `accounting/costs.rs`
  (`storage_cost_consume`, `storage_cost_produce`, `comm_body_copy_bytes`,
  `comm_data_copy_bytes`); `nesting.rs`; `rspace++` `trace/event.rs`
  (`Consume::create`, `Produce::create`); `matcher/match.rs` (`get`).
- **Counted.** Only the bytes given to Blake2b have a counter. One send
  and one receive of W1 that do not fire hash 2,758 bytes in play at size 1,
  and 2,762 for each pair at size 64 (176,782 in all). One pair of W5 hashes
  3,319 bytes. No COMM happens, so the walks at a COMM (the refund, the copy
  cost, the seal facts, the clones) are not run at all in these workloads.
  The counter does not say which hashes these are. Walks by `encoded_len`,
  the nesting probe and the serialiser, and clones of a continuation, have
  no counter.
- **Still read, not counted.** A receive's continuation body is walked whole by: the
  nesting check, the storage cost, the event hash (which also serialises it),
  and then at its COMM by the storage refund, the copy cost, the body's seal
  facts, and three clones (`ProduceCandidate`, the `wk` built in
  `locked_consume` even when a match is found, `wrap_result`). A datum is
  walked by the nesting check, the storage cost, the hash and `data_size`, and
  at its COMM by the refund and the copy cost. `Matcher::get` computes
  `data.encoded_len() + pattern.encoded_len()` on every probe, though the
  datum's size and the pattern sizes are already stored with them.
- **Measured in part.** The nesting check does not only walk the term; it
  deep-clones it at every level of nesting. See [Q-02](Q-02.md).
- **Proposed.** Compute each size once and carry it with the term. Use the
  stored sizes in the matcher. Build `wk` only when the receive is stored.
- **Gains.** Every COMM, by the size of its body and data.
- **Counter needed.** Bytes walked by `encoded_len`, the nesting probe and the
  serialiser, per operation; clones of a continuation per COMM.

### 5. Replay keeps a second copy of what the deploy did, for every deploy

- **Where.** `rspace++/src/rspace/replay_rspace.rs`, `consume`, `produce`,
  `search_work`, `guard_replay`; `guard_walk.rs`, `load_data`,
  `load_receives`, `load_joins`, `produce`;
  `casper/src/rust/rholang/replay_runtime.rs`, `replay_deploy`.
- **Path read.** Replay clones every receive (channels, patterns,
  continuation) and every datum into notes as it runs. After the term it
  builds two more hot stores on the state before the deploy and walks the log
  twice. Each walk copies the notes again. The guard walk clones the sent
  datum at every send, and loads and clones every waiting receive and every
  stored datum of each join group the deploy touches. It does this whether or
  not any receive in the deploy or in those groups has a charged guard.
  Channels are also hashed again where `Consume::create` already hashed them.
- **Ruling.** The guard walk on replay is what catches a proposer who omits
  a charge, so an empty log is no reason to skip it. Skipping is class 1 only
  for a deploy that provably issues no guarded receive.
- **Read against the ruling: that condition is not enough.** The walk does
  three things that do not depend on the deploy's own receives.
  - A send from the deploy can arrive at a guarded receive that an earlier
    deploy stored. Play charges that arrival (`guard_send_arrival`), and the
    walk is what refuses a log that omits the charge (`Walk::checked`:
    "had new candidates at an arrival that records no guard charge").
  - The walk returns the starved marks, and `guard_replay` writes them into
    replay's store.
  - `Walk::comm` refuses a COMM whose receive is starved or not waiting, or
    whose datum is not waiting, at that point in the log.

  So this session does not propose to skip the walk for any deploy.
- **Proposed.** (a) In `Walk::produce`, load the data of a join group only
  when one of its waiting receives has a charged guard. Play already does
  this: `guard_send_arrival` leaves a group before it reads the group's data.
  (b) Share replay's notes with the two walks; do not copy them.
- **Risk.** (a) is class 1 by reading. The walk reads a group's data only to
  build the candidates of a receive with a charged guard. Every write to the
  walk's data (`produce`, `comm`) loads the channel first, and a load reads
  the state before the deploy, so a channel that is loaded later holds the
  same data as one that is loaded now. The receives of each group are still
  loaded. (b) is class 1; it changes no value.
- **Gains.** Every replayed deploy; most where the deploy sends on channels
  of system contracts with many waiting receives and stored data.
- **Counter.** `StoreRead` counts the walk's loads. Bytes cloned into the
  notes and by each walk have no counter (see "Counters").

### 6. A channel is hashed and cloned many times in one operation

- **Where.** `rspace++/src/rspace/hot_store.rs` (`shard_of`, every `get_` and
  `put_`); `rspace/locks.rs` (`produce_lock`); `ops_produce.rs`
  (`locked_produce`, `run_matcher_for_channels`); `ops_guard.rs`
  (`guard_send_arrival`); `space_matcher.rs` (`dfs_over_matches`).
- **Path read.** The store's maps are keyed by the channel itself. Each call
  hashes the channel's whole structure twice (the shard and the map), and
  `get_continuations_arc` first clones the channel list to make a key. One
  send calls `get_joins` twice, and each call clones every join group. It
  fetches the continuations of a group twice and the data of a channel twice
  (the guard pass, then the search, or the charge of a group after a match). The search keys a `HashMap` and a `HashSet` by channel, and the set
  clones the channel at each step.
- **Proposed.** Hash a channel once per operation (the event already holds
  its hash) and fetch each group once.
- **Gains.** Every send and receive; more with long channel names and joins.
- **Counter needed.** Structural hash passes over a channel, and store reads,
  per operation.

### 7. The first touch of a channel reads history three times

- **Where.** `rspace++/src/rspace/hot_store.rs`,
  `get_data_from_history_store`, `get_cont_from_history_store`,
  `get_joins_from_history_store`;
  `history/instances/rspace_history_reader_impl.rs`, `fetch_data`.
- **Path read.** Data, continuations and joins are separate reads. Each
  serialises and hashes the channel again and reads the trie. For a name made
  in the running deploy all three must miss.
- **Proposed.** Share the channel's hash between the three reads. Class 1.
- **Ruled out.** The former part (b), no history read for a name the running
  deploy made, is not class 1 by ruling. It is not proposed, not relied on
  and not investigated.
- **Gains.** Every first touch of a channel.
- **Counter.** `BytesHashed` and `StoreRead` per operation. History reads
  have no counter of their own (see "Counters").

### 8. Adding to or taking from a channel moves everything on it

- **Where.** `rspace++/src/rspace/hot_store.rs`, `put_datum`,
  `put_continuation`, `remove_datum`, `remove_continuation`.
- **Path read.** Each list is a `Vec`. A put inserts at the front and a
  removal takes from the middle, so both move the rest. The map is shared
  with each soft checkpoint, so the first change after a checkpoint copies the
  whole list. A channel that gathers n data pays in the order of n squared.
- **Proposed.** A list with cheap front insertion, keeping the order that
  indices mean today.
- **Risk.** Class 1 if the order and the indices are kept. If either changes,
  the stored order can change; that would need its own check.
- **Gains.** Channels with a backlog.
- **Counter needed.** Elements moved and lists copied per put and removal.

### 9. The charging wrapper and each charge

- **Where.** `rholang/src/rust/interpreter/storage/charging_rspace.rs`,
  `metered`, `with_theories`, `handle_result`;
  `accounting/mod.rs`, `CostManager::charge`, `push_log`.
- **Path read.** Each space operation is wrapped in three task-local scopes
  and at least two boxed futures, and clones the cost manager for each. One
  charge reads two task-locals and takes three locks (the cost state, the
  COMM ledger, the cost log), four for a refund. `handle_result` makes five or
  more charges for one COMM, some of amount zero.
- **Proposed.** (a) Enter the scopes once per evaluation where that is
  equivalent. (b) Batch a COMM's charges under one lock. (c) Do not make a
  charge of amount zero.
- **Ruling.** Trace every reader of the cost log before proposing to drop
  zero-amount charges; if anything compares entries, it is class 2.
- **Readers of the cost log, traced.** The log is `CostManager::log`, written
  only by `push_log`. It is read only through `get_log` and cleared only
  through `clear_log`. `RhoRuntimeImpl::get_cost_log` and `clear_cost_log`
  wrap them. No code under any crate's `src` calls any of the four; the
  casper, node and models crates do not read the log. The readers are tests:
  - `rholang/tests/f1r3lang_theory_install.rs`. It compares the number of
    entries with the index of a charge (`get_log().len() == charge_index`),
    and it compares the sorted list of every entry of play with that of
    replay (`charges_without_search`). Both count zero-amount entries.
  - `rholang/tests/storage_left_in_space_spec.rs`. It compares the sum and
    the operation names of the storage entries.
  - `rholang/tests/accounting/cost_accounting_spec.rs`. It returns the whole
    log to its cases.
  - `rholang/tests/search_charge_spec.rs`. It asks only whether a search
    entry above zero exists.

  Entries are compared, so (c) is **class 2**.
- **A zero charge also does three things outside the log.** These are in
  `CostManager::charge`, and each is a reason on its own that (c) is not
  class 1.
  - It fails with `OutOfPhlogistonsError` when the deploy's phlo is already
    below zero. Without it the deploy stops at a later charge.
  - It calls `CommLedger::on_work_of(record, 0)`, which makes an entry for
    the seal's surface if none exists. `take_work` then returns that surface
    with zero phlo.
  - Under a gated seal with a firing in scope it calls
    `firing.charge(record, 0, reserve)`.
- **Risk.** (a) is class 1 where the scopes hold the same values. (b) is
  class 1 only if the entries keep their order and count and the
  out-of-phlo error is raised at the same charge; that must be shown before
  it is proposed. (c) is class 2 and is not proposed in this survey.
- **Gains.** Every operation, by a fixed amount. Small next to 1 to 6 unless
  the term is tiny.
- **Counter.** `LockAcquire` covers the reducer's and the store's locks. The
  three locks of one charge are in `accounting/mod.rs` and
  `accounting/comm_ledger.rs`, which have no call site yet (see "Counters").

### 10. Metrics, clocks and spans on the path of every operation

- **Where.** `rspace++/src/rspace/rspace/ops_produce.rs` (8 metrics calls, 7
  clock reads), `ops_consume.rs` (5, 5), `ispace_impl.rs`, `rspace/locks.rs`,
  `hot_store.rs` (38 metrics calls in the file), `space_matcher.rs`,
  `rholang/src/rust/interpreter/reduce.rs` (`is_mergeable_channel`,
  `eval_inner`).
- **Path read.** These are counts of calls in the source, not of calls
  executed. With the Prometheus recorder that the node installs, each call
  looks its key up.
- **Proposed.** Hold the handles, or put the per-step timings behind the
  feature that Session P is adding.
- **Gains.** Every operation, by a fixed amount. Whether it matters needs a
  count.
- **Counter needed.** Metrics calls and clock reads executed per operation.

## The suspects I was given

| Suspect | Verdict by reading |
| --- | --- |
| The arrival pass re-evaluates guards for every candidate | Part confirmed. For a send it decides only the new candidates, but it matches every datum and walks the whole product (2). A starved receive and a duplicate datum rerun old candidates by ruling. The larger waste is the second decision in the search (2). |
| The charging wrapper and its task-local | Confirmed, fixed cost (9). |
| History and trie reads and hashing per produce and consume | Confirmed (6, 7). |
| Clones of Par in the matcher | Confirmed (1, 4). |
| Work replay repeats that play already did | Confirmed, and replay adds work of its own (5). |
| Lock scope in `CostManager::charge` | Dismissed. Integration already has the narrowed lock and the cached address text of `ca/fix-cost-charge-hot-path` (compared by diff). What is left is the number of locks per charge (9). |

## Seen, not ranked

- `eval_inner` spawns one task for each parallel term and clones the
  environment and the reducer for each.
- A persistent send or receive clones its channel and data, or its binds,
  body and guard, on every issue, for the reissue.
- `guard::arrival_budget` and `guard::charge` each rebuild the payer's record
  from the continuation, for each waiting receive at each arrival.
- `self.space.is_replay().await` is a boxed call after every operation.

## Counts

Session P's workloads at `7e9cd2b6`, run in the session workspace on this
branch, debug build:

```
cargo test -p rholang --features "f1r3lang-ddl shared/perf-counters" \
  --test opt_workloads -- --ignored --nocapture baseline
```

The harness reads the counters around play's evaluation only. Replay and
the checkpoint are not in these counts, so suspect 5 has none. The lock
count includes the charge path's locks.

**No receive of a workload deploy fires in play.** The play log of W1, W2,
W4, W5, W6 and W7 has no COMM event at any size; only the install deploys of
W3, W4 and W6 have COMMs. Found with a temporary print of the log's COMM
events, and of `seal::holds_comm`: every COMM of a workload deploy is
refused at the hold. The hold needs 1,000,000,129 or 1,000,000,130 from the
deployer's wallet, which is the firing bound (the deploy's phlo limit of
1,000,000,000) and the follow-on charge. The harness's `Limit` gives that
wallet exactly 1,000,000,000. Replay admits every COMM but follows the
log, so the roots agree and the harness's assertions pass. The harness is
Session P's; this session did not change it. A wallet limit above the
deploy's phlo limit, or a smaller phlo limit, should let the COMMs fire.

So the "pairs" column below is sends and receives that arrive and wait. It
is not COMMs, as an earlier version of this table said.

| W | size | pairs | COMMs | guard charges | matcher_call | guard_eval | store_read | store_write | lock_acquire | bytes_hashed |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| W1 | 1 | 1 | 0 | 0 | 2 | 0 | 3 | 3 | 60 | 2,758 |
| W1 | 8 | 8 | 0 | 0 | 16 | 0 | 24 | 24 | 382 | 22,064 |
| W1 | 64 | 64 | not read | 0 | 128 | 0 | 192 | 192 | 2,958 | 176,782 |
| W5 | 1 | 1 | 0 | 1 | 3 | 2 | 3 | 3 | 65 | 3,319 |
| W5 | 8 | 8 | 0 | 8 | 24 | 16 | 24 | 24 | 422 | 26,552 |
| W5 | 64 | 64 | not read | 64 | 192 | 128 | 192 | 192 | 3,278 | 212,686 |
| W4 | 1 | 1 | 0 | 0 | 2 | 0 | 13 | 3 | 92 | 4,043 |
| W4 | 4 | 4 | 0 | 0 | 32 | 0 | 46 | 12 | 305 | 14,186 |
| W4 | 16 | 16 | 0 | 0 | 512 | 0 | 178 | 48 | 1,157 | 54,764 |
| W6 | 1 | 1 | 0 | 1 | 3 | 2 | 17 | 3 | 103 | 5,423 |
| W6 | 4 | 4 | 0 | 4 | 48 | 32 | 86 | 12 | 376 | 19,706 |
| W6 | 16 | 16 | not read | 16 | 768 | 512 | 722 | 48 | 1,828 | 76,844 |

The COMM column was read at sizes 1 and 8 for W1 and W5, and at the sizes
shown for W4 and W6. Every count in this table is of work that ends in a
refusal, so none of it is the cost of a COMM. The counts must be taken
again when the workloads fire.

### W4's allocations are not linear: the refused hold, once for each pair

Session R measured 2,745 allocations for each part of W4 at size 4 and 5,704
at size 16, with the same term work. Profiled here with the `dhat` allocator
around play and replay of W4 at sizes 4, 8 and 16 (a temporary test, not on
the branch): the allocations fit a part for each send and receive and 264
for each pair of a receive and a waiting datum. There are n² pairs, because
no COMM fires and every receive tries every datum.

Of the 264 for each pair:

- 183 are in `seal::admits_comm`, in `holds_comm`: the hold that is
  refused. 144 of them are in `MembraneMeter::hold`, under
  `WalletOwner::from_canonical_bytes`.
- 25 more are in the search's leaf outside the hold, where the matched data
  are cloned for `check_commit`.
- 56 are the probe: the match and the clone of the datum that matched.

The counters agree: `datum_clone` is 32, 128 and 512 at sizes 4, 8 and 16,
two clones for each pair, and 450 bytes for each clone.

So the growth is the product of candidates under the harness's refusal, as
for the matcher calls. It is not suspect 1 alone: the probe and its clone
are about a fifth of it. Two things remain when the workloads fire. A
receive still probes and clones every waiting datum before it takes one
(suspect 1; W8 measures it). And one call of `holds_comm` makes about 183
allocations, which is then paid once for each COMM and once more for each
candidate that is refused; the accounting code is Session S's, so this is
given to the manager and not chased here.

## Found while reading

- **A COMM can commit on a candidate whose guard the pass never priced.**
  `guard_pass::is_candidate` refuses a candidate in which two binds on one
  channel take the same datum. `space_matcher::dfs_over_matches` allows it
  when the datum is persistent. For `for (x <- c & y <- c where ...)` and a
  persistent datum on `c`, the search can decide the guard on a candidate
  that no pass ran, and the guard payer is not charged for that work. It is
  written up in [Q-01](Q-01.md) for Session P to confirm or refute.

## Counters

Call sites use `shared::rust::perf_counters` and need the feature
`shared/perf-counters`. With the feature off they are empty inlined calls.

| Counter | Call sites |
| --- | --- |
| `MatcherCall` | `space_matcher.rs`: each `Match::get` probe of a search, and each `check_commit` at a leaf. `guard_pass.rs`: each `Match::get` probe of a pass. |
| `GuardEval` | `guard_pass.rs`: each `guard_work` that returns work. `space_matcher.rs` (`extract_first_match`) and `rspace/ops_consume.rs` (`locked_consume`): each `check_commit` for a receive that has a guard size. |
| `StoreRead` | `hot_store.rs`: `get_continuations_arc`, `get_data_arc`, `get_data_at`, `get_joins`. One for each read, whether the hot store or history serves it. |
| `StoreWrite` | `hot_store.rs`: `put_`, `install_` and `remove_` of continuations, data and joins. |
| `LockAcquire` | `striped_locks.rs`: each stripe. `hot_store.rs`: each shard lock of `ShardedMap` and the checkpoint lock. `reduce.rs`: the deferred-dispatch queue, `trapped_gprivates`, `funding`, `merge_chs`, `deploy_data`. `accounting/mod.rs`: the cost state, the credits and the cost log in `charge`, `push_log`, `get` and `set`. `accounting/comm_ledger.rs`: each lock of the ledger. |
| `BytesHashed` | `hashing/blake2b256_hash.rs`, `Blake2b256Hash::new`: every Blake2b-256 hash made by `rspace++`, the history trie's included. |
| `GuardArrival` | `guard_pass.rs`: the same place as the pass's `GuardEval`. |
| `GuardSearch` | `space_matcher.rs` and `rspace/ops_consume.rs`: the same places as the search's `GuardEval`. |
| `DatumClone`, `DatumCloneBytes` | `space_matcher.rs`: the clone of each datum that matches a probe, the clones of the matched data at each leaf, and the two clones for each datum of the candidate that is returned. `rspace/ops_consume.rs`: the two clones for each datum of a result. `rspace/ops_produce.rs`: the clone when a stored datum is still shared. The bytes are the datum's recorded size. |
| `ContClone` | `space_matcher.rs`: the continuation of the candidate that a send's search returns. `rspace/ops_consume.rs`: the continuation stored with a waiting receive, the fallback when it is marked starved, and the one in a result. `ContCloneBytes` has no call site: `rspace++` has no size for a continuation. |
| `HistoryRead` | `hot_store.rs`: each read of data, continuations or joins that goes to the history reader. |
| `ChargeMade` | `accounting/mod.rs`, `CostManager::charge`; `guard.rs`, `charge`. |

What was checked in the session workspace:

- `cargo check -p rspace_plus_plus`, with the feature off and with
  `--features shared/perf-counters`: both pass.
- `cargo test -p rspace_plus_plus --lib`, feature off and feature on: 211
  passed, 1 ignored, both ways.
- `rholang` now builds here, with the `protoc` of `grpcio-tools`
  (libprotoc 35.1). `cargo check -p rholang` passes with the feature off.
  The workload test builds with `f1r3lang-ddl` and `shared/perf-counters`,
  and its seven correctness tests pass. The manager compiled `297fdf58` with
  the counters off and on and ran four guard and seal specs.
- Not run here: the rest of the `rholang` test set, and any `casper` test.

What the published counters cannot tell apart. Session P is adding counters
for the guard split, the clones, the history reads and the charges; the
others stay uncounted.

- `GuardEval` by pass and by search (suspect 2).
- Clones of a datum and of a continuation, and bytes cloned (suspects 1, 4,
  5). `AllocCount` and `AllocBytes` need the harness's allocator and give
  totals only.
- Bytes walked by `encoded_len` and by the nesting probe (suspect 4).
- History reads apart from hot reads, and history reads that find nothing
  (suspect 7).
- Structural hash passes over a channel by the store's maps (suspect 6).
  `BytesHashed` counts Blake2b only.
- Elements moved and lists copied by a put or a removal (suspect 8).
- Charges made (suspect 9). The locks of the charge path are now counted.
- Metrics calls and clock reads executed (suspect 10).
- The `DashMap` history caches lock inside the map and are not counted.
