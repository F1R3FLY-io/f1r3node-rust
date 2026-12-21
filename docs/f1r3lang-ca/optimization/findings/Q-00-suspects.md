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
term depth. [Q-03](Q-03.md) is the cost of a hold. [Q-04](Q-04.md),
[Q-05](Q-05.md) and [Q-06](Q-06.md) are suspects 9, 6 and 7 as counted.
[Q-closing](Q-closing.md) is the table for the triage sheet.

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
- **Counted, for a receive.** With the workloads firing (opt-P at
  `e7048cf7`): W8 puts n data on one channel and one receive that matches
  only one of them. The n sends arrive first. The receive makes n probes
  and one `check_commit` (9, 33 and 65 matcher calls at sizes 8, 32 and
  64) and 6 datum clones at every size. W8 cannot tell a search that must
  look at every datum from one that looks on after it has a match, because
  only one datum matches.
- **Counted, with a receive that matches every datum.** W10 (opt-P at
  `a079e4c8c`) is W8 with `for (@x <- @"w10c")`. At sizes 8, 32 and 64 it
  makes 9, 33 and 65 matcher calls and 13, 37 and 69 datum clones, for one
  COMM that takes one datum: n probes and n + 5 clones. These replace the
  off-branch figures, and they are the same numbers. A receive probes and
  clones every waiting datum that matches, where one is enough.
- **W11 does not show the send's side.** W11 is a join of two channels
  with n data on one and a send on the other, in one deploy. In the run
  the receive arrived last: W11 has n + 4 store writes, which is every
  send stored and then one COMM, and 2n + 6 store reads, which leaves no
  read for a send that finds a join group. So W11 counts a receive that
  arrives at a join: n + 2 matcher calls and n + 11 datum clones (10 and
  19, 34 and 43, 66 and 75 at sizes 8, 32 and 64). To count the send, the
  join must wait before the send is run, which one deploy does not
  ensure.
- **Off-branch: a send that arrives at a waiting join.** A temporary run
  in two deploys, on no branch: the first deploy stores the join and n
  data on its first channel; the second sends on its second channel, and
  only the second is counted. At n of 1, 8, 32 and 64 the send's deploy
  makes 3, 10, 34 and 66 matcher calls and 12, 19, 43 and 75 datum clones,
  for one COMM: n + 2 and n + 11 again. So the search that a send starts
  also probes and clones every datum on the other channel. This is the
  case the suspect was first read from.
- **Counted, for every COMM.** The one datum of a plain COMM is cloned 6
  times (W1: 6, 48, 192 and 384 clones for 1, 8, 32 and 64 COMMs): once at
  the probe, once at the leaf, twice in the candidate and twice in the
  result. The continuation is cloned twice.
- **Still read, not counted.** In play a send must be used by the COMM it
  starts (`send_must_be_used`, ruling R-1). The search still matches each
  bind's pattern against every datum on the bind's channel, and for each
  datum that matches it clones the whole datum (`removed_datum:
  datum.a.clone()`) and its event. The depth-first search then walks every
  combination and asks at the leaf whether the arriving datum is in it.
- **Workload asked for.** W11 in two deploys, so that the join waits
  before the send arrives.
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
- **Counted.** With the workloads firing, every guarded COMM of W5 has one
  guard decision in the arrival pass and one in the search, for one guard
  charge: `guard_arrival` and `guard_search` are each 1, 8, 32 and 64 at
  sizes 1, 8, 32 and 64, with 1, 8, 32 and 64 COMMs. W2 and W7 are the same
  for each guarded COMM. A guarded COMM has 3 matcher calls where a plain
  COMM has 2.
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
  is the verdict it reaches with `i64::MAX`.
- **Answered.** Session S: a budgeted verdict of the checker other than
  `Undecided` with cause `Budget` always equals the unlimited verdict
  (`findings/S-note-budget.md` on `f1r3lang-ca/opt-S`; not on this branch,
  and not read by this session). By the manager's ruling the kept verdict
  is class 1 for where-conditions as well, apart from the starved case.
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
- **Counted.** With the workloads firing, one plain COMM of W1 hashes about
  3,620 bytes in play (231,714 for 64), clones its datum 6 times and its
  continuation twice, makes 19 charges and takes about 84 locks. Play and
  replay of it make about 3,018 allocations. Of those, the nesting check is
  at least 110 (78 on the continuation, 32 on the data; see
  [Q-02](Q-02.md)) and the holds are 290 (see [Q-03](Q-03.md)). Walks by
  `encoded_len` and by the serialiser have no counter.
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
- **Finding file.** [Q-05](Q-05.md).
- **Counted.** A plain COMM of W1 is three operations (the send, the
  receive, and the send in the body) and makes 5 store reads. A send that
  only waits makes 2 (W8: 2 more reads for each further datum). The code
  has two reads of the joins in a send, one in `produce_lock` and one in
  `locked_produce`, and those account for the 2, and for 4 of the 5. The
  counter does not name the kind of read, so that the two are the joins is
  from reading. Structural hash passes have no counter. A send of an
  integer that only waits gives 980 bytes to Blake2b.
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
- **Finding file.** [Q-06](Q-06.md).
- **Counted.** Two history reads for each new channel, not three, on these
  workloads: W1 has 130 history reads for 64 COMMs on 64 new channels, and
  W8 has 4 at every size, for its two channels. By reading, the two are the
  joins and the data; continuations are read from history only when a
  receive is stored or a join group is found, which W1 and W8 do not do
  on a new channel. Every one of these reads is for a name with nothing
  in history. That is the case of part (b), which is ruled out, so on
  these workloads the proposal left for this suspect saves the hashing of
  one read in two and no read.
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
- **Uncounted, and lowest of the ten.** Elements moved have no
  counter. Session R's allocation figures for W8 are linear in the number
  of waiting data, in count and in bytes (about 186 allocations and 75 KB
  for each datum at sizes 8, 32 and 64). A move inside a `Vec` does not
  allocate, and a copy of a list of n pointers is small next to 75 KB, so
  those figures would not show it. It can matter only for channels with far
  more data than the workloads have. Lowest of the ten until a workload
  with thousands of data on one channel says otherwise.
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
- **Finding file.** [Q-04](Q-04.md).
- **Counted.** A plain COMM of W1 makes 19 charges (1,218 for 64) and a
  guarded COMM of W5 makes 21. A send that only waits makes 4 (W8). A plain
  COMM takes 84 locks, and 65 of them are in the charge path: with the
  charge path's lock sites counted apart in a temporary run, W1 at size 64
  has 1,222 locks outside it and 4,169 inside it, which is 3.4 locks for
  each charge. W5 and W8 give 3.3 and 3.5. So about three quarters of the
  locks of a COMM are taken to charge, and the store and the reducer take
  19.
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
- **Counter.** `LockAcquire` and `ChargeMade`. The split of the locks
  between the charge path and the rest was read with a temporary change,
  because both use `LockAcquire`.

### 10. Metrics, clocks and spans on the path of every operation

- **Where.** `rspace++/src/rspace/rspace/ops_produce.rs` (8 metrics calls, 7
  clock reads), `ops_consume.rs` (5, 5), `ispace_impl.rs`, `rspace/locks.rs`,
  `hot_store.rs` (38 metrics calls in the file), `space_matcher.rs`,
  `rholang/src/rust/interpreter/reduce.rs` (`is_mergeable_channel`,
  `eval_inner`).
- **Path read.** These are counts of calls in the source, not of calls
  executed. With the Prometheus recorder that the node installs, each call
  looks its key up.
- **Not counted, by ruling.** No counter. It stays as read; the flame
  graph from Meredith's hosts will show its share of time.
- **What to look for in the flame graph.** The names are from the crates'
  public API and from this repository; check the spelling against the
  graph.
  - The metrics macros: frames under `metrics::recorder::with_recorder`,
    `metrics::key::Key` (building and hashing a key), and the recorder's
    `register_counter`, `register_histogram` and `register_gauge`
    (`metrics_exporter_prometheus::recorder::PrometheusRecorder`), with
    `metrics_util::registry::Registry::get_or_create_counter` and its
    histogram and gauge forms below them.
  - Clock reads: `std::time::Instant::now` and `Instant::elapsed`, and
    `clock_gettime` below them, under `locked_produce`, `locked_consume`,
    `produce_lock` and `consume_lock`.
  - The hot store's own bookkeeping: `InMemHotStore::update_history_cache_metrics`
    and `InMemHotStore::enforce_history_cache_bounds`, which run on every
    read that the hot store does not answer.
  - Spans: `tracing::span::Span::new` and `tracing_core::dispatcher`
    frames under the same four functions and under
    `DebruijnInterpreter::eval_inner`.
  - In the reducer: `DebruijnInterpreter::is_mergeable_channel`.

  The share to read is the sum of these under `ChargingRSpace` produce and
  consume, against the whole of those two.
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

Session P's workloads with the funding fixed (W10 and W11 from opt-P at
`a079e4c8c`, the others at `e7048cf7` and unchanged in the later run), run in
the session workspace on this branch, debug build:

```
cargo test -p rholang --features "f1r3lang-ddl shared/perf-counters" \
  --test opt_workloads -- --ignored --nocapture baseline
```

The harness reads the counters around play's evaluation only. Replay and
the checkpoint are not in these counts, so suspect 5 has none.

| W | size | COMMs | matcher_call | guard_arrival | guard_search | datum_clone | cont_clone | store_read | history_read | store_write | lock_acquire | charge_made | bytes_hashed |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| W1 | 1 | 1 | 2 | 0 | 0 | 6 | 2 | 5 | 4 | 3 | 99 | 21 | 3,816 |
| W1 | 8 | 8 | 16 | 0 | 0 | 48 | 16 | 40 | 18 | 24 | 687 | 154 | 29,114 |
| W1 | 32 | 32 | 64 | 0 | 0 | 192 | 64 | 160 | 66 | 96 | 2,703 | 610 | 115,938 |
| W1 | 64 | 64 | 128 | 0 | 0 | 384 | 128 | 320 | 130 | 192 | 5,391 | 1,218 | 231,714 |
| W5 | 1 | 1 | 3 | 1 | 1 | 6 | 2 | 5 | 4 | 3 | 104 | 23 | 4,377 |
| W5 | 8 | 8 | 24 | 8 | 8 | 48 | 16 | 40 | 18 | 24 | 727 | 170 | 33,602 |
| W5 | 32 | 32 | 96 | 32 | 32 | 192 | 64 | 160 | 66 | 96 | 2,863 | 674 | 133,890 |
| W5 | 64 | 64 | 192 | 64 | 64 | 384 | 128 | 320 | 130 | 192 | 5,711 | 1,346 | 267,618 |
| W8 | 1 | 1 | 2 | 0 | 0 | 6 | 2 | 5 | 4 | 3 | 96 | 20 | 3,802 |
| W8 | 8 | 1 | 9 | 0 | 0 | 6 | 2 | 19 | 4 | 10 | 236 | 48 | 10,662 |
| W8 | 32 | 1 | 33 | 0 | 0 | 6 | 2 | 67 | 4 | 34 | 716 | 144 | 34,182 |
| W8 | 64 | 1 | 65 | 0 | 0 | 6 | 2 | 131 | 4 | 66 | 1,356 | 272 | 65,542 |
| W10 | 1 | 1 | 2 | 0 | 0 | 6 | 2 | 5 | 4 | 3 | 99 | 21 | 3,828 |
| W10 | 8 | 1 | 9 | 0 | 0 | 13 | 2 | 19 | 4 | 10 | 239 | 49 | 10,695 |
| W10 | 32 | 1 | 33 | 0 | 0 | 37 | 2 | 67 | 4 | 34 | 719 | 145 | 34,239 |
| W10 | 64 | 1 | 65 | 0 | 0 | 69 | 2 | 131 | 4 | 66 | 1,359 | 273 | 65,631 |
| W11 | 1 | 1 | 3 | 0 | 0 | 12 | 2 | 8 | 6 | 5 | 147 | 32 | 5,484 |
| W11 | 8 | 1 | 10 | 0 | 0 | 19 | 2 | 22 | 6 | 12 | 308 | 67 | 12,547 |
| W11 | 32 | 1 | 34 | 0 | 0 | 43 | 2 | 70 | 6 | 36 | 860 | 187 | 36,763 |
| W11 | 64 | 1 | 66 | 0 | 0 | 75 | 2 | 134 | 6 | 68 | 1,596 | 347 | 69,051 |

For each plain COMM, from W1 at size 64: 2 matcher calls, 6 datum clones,
2 continuation clones, 5 store reads of which 2 go to history, 3 store
writes, 84 locks, 19 charges, 3,620 bytes hashed. The datum of W1 is an
integer, 4 bytes, so the clones are cheap here; the count is what matters
for larger data. For each datum that waits in W8: 2 store reads, 1 store
write, 20 locks, 4 charges and 980 bytes hashed.

The first baseline, at `7e9cd2b6`, had no COMM in any workload, because the
harness's wallet could not cover the hold. Its counts were of sends and
receives that arrive and wait. They are replaced by the table above. The
next section is from that baseline and is kept because it explains
Session R's question about it.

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
candidate that is refused. That is written up in [Q-03](Q-03.md).

### W6 at size 16: Session S's 152 where-checks

With the workloads firing, W6 at size 16 has 136 guard decisions in the
arrival pass and 16 in the search on this branch, and `guard_eval` is 152,
their sum. 136 is 1 + 2 + ... + 16, which fits a pass that decides every
waiting candidate while each COMM takes one away; which arrival decides how
many was not traced. Session S
ties the 136 and the 16 to 152 where-checks. That agrees with these counts:
one where-check for each guard decision, in play. `WhereCheck` has no call
site on this branch, so Session S's 152 was not seen here.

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
