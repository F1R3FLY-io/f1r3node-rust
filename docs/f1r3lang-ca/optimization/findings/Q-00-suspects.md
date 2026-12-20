# Q-00: the ten strongest suspects in the reducer and RSpace, ranked

Session Q, 2026-12-20. Base: `f1r3lang-ca/integration` at `6b5996f4`.

**Everything here is read, not run.** No counter exists yet (Session P's
`perf-counters` API is not published), so no count is measured. Each suspect
names the counter it needs. The ranking is by the work per COMM that the code
path shows, and it can change when counts arrive. Each suspect becomes its own
file `Q-nn.md` when it has a count.

This log cites no Glossary anchors. The STE Check and the reference checker
were not run.

Risk classes: 1, no observable change; 2, changes what is charged; 3, changes
stored bytes or the state root. Every proposal below is meant as class 1. Two
have a part that needs a ruling before it is class 1; they say so.

## Ranked

### 1. A send's search matches every stored datum again, and clones it

- **Where.** `rspace++/src/rspace/space_matcher.rs`,
  `extract_data_candidates_using` and `dfs_over_matches`; called for each
  waiting receive from `extract_first_match`.
- **Path read.** In play a send must be used by the COMM it starts
  (`send_must_be_used`, ruling R-1). The search still matches each bind's
  pattern against every datum on the bind's channel, and for each datum that
  matches it clones the whole datum (`removed_datum: datum.a.clone()`) and its
  event. The depth-first search then walks every combination and asks at the
  leaf whether the arriving datum is in it. For a receive with one bind and n
  stored data, that is n + 1 pattern matches and up to n + 1 clones where one
  match is enough.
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
- **Path read.** At an arrival the pass runs the guard on each new candidate
  to price it, and keeps only the phlo. The search then matches the same
  patterns again and runs the guard again on the same candidates for the
  verdict. On a receive's arrival both run over all candidates. The pass also
  matches every datum on every channel and walks the whole product, although
  for a send only candidates with the arriving datum are new.
- **Proposed.** Keep the pass's verdicts for the search of the same arrival.
  The charge is the pass's and does not change.
- **Gains.** Every guarded receive; largest for where-conditions, whose check
  runs the generated logic's checker.
- **Counter needed.** Guard decisions per arrival, split by pass and search.

### 3. Each where-condition check reads and copies the whole stored theory

- **Where.** `rholang/src/rust/interpreter/f1r3lang_oslf.rs`,
  `Formulae::resolve`, through `LogicImages::logic_by_hash`;
  `f1r3lang_theory_store.rs`, `stored_theory` and `read_single`.
- **Path read.** For each candidate, `stored_theory` reads the theory's value
  datum with `get_data`, which clones the datum, and `read_single` copies the
  bytes out again. Then the image cache is asked by hash, and on a hit the
  bytes are not used. `recognise` also rebuilds the guard's Par and compares
  it with the guard, and the sorted-condition cache builds a key that copies
  the written condition. With suspect 2 this happens twice per candidate.
- **Proposed.** Ask whether the value is present without copying it, and read
  the bytes only on a cache miss. Recognise a guard once per receive.
- **Gains.** Every where-guarded receive, by the size of the theory for each
  check.
- **Counter needed.** Theory value reads and bytes copied per guard decision.

### 4. The same term is walked many times in one operation

- **Where.** `rholang/src/rust/interpreter/storage/charging_rspace.rs`
  (`consume`, `produce`, `handle_result`); `accounting/costs.rs`
  (`storage_cost_consume`, `storage_cost_produce`, `comm_body_copy_bytes`,
  `comm_data_copy_bytes`); `nesting.rs`; `rspace++` `trace/event.rs`
  (`Consume::create`, `Produce::create`); `matcher/match.rs` (`get`).
- **Path read.** A receive's continuation body is walked whole by: the
  nesting check, the storage cost, the event hash (which also serialises it),
  and then at its COMM by the storage refund, the copy cost, the body's seal
  facts, and three clones (`ProduceCandidate`, the `wk` built in
  `locked_consume` even when a match is found, `wrap_result`). A datum is
  walked by the nesting check, the storage cost, the hash and `data_size`, and
  at its COMM by the refund and the copy cost. `Matcher::get` computes
  `data.encoded_len() + pattern.encoded_len()` on every probe, though the
  datum's size and the pattern sizes are already stored with them.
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
- **Proposed.** Run the guard walk's loading only for a group that has a
  receive with a charged guard. Share the notes with the walks; do not copy
  them.
- **Gains.** Every replayed deploy; most where the deploy touches system
  contracts with many waiting receives.
- **Counter needed.** Bytes cloned into replay's notes and by each walk; data
  and receives loaded per walk; deploys whose walk found no charged guard.

### 6. A channel is hashed and cloned many times in one operation

- **Where.** `rspace++/src/rspace/hot_store.rs` (`shard_of`, every `get_` and
  `put_`); `rspace/locks.rs` (`produce_lock`); `ops_produce.rs`
  (`locked_produce`, `run_matcher_for_channels`); `ops_guard.rs`
  (`guard_send_arrival`); `space_matcher.rs` (`dfs_over_matches`).
- **Path read.** The store's maps are keyed by the channel itself. Each call
  hashes the channel's whole structure twice (the shard and the map), and
  `get_continuations_arc` first clones the channel list to make a key. One
  send calls `get_joins` twice, and each call clones every join group. It
  fetches the continuations of a group up to three times and the data of a
  channel up to three times (guard pass, search, charge of the groups after a
  match). The search keys a `HashMap` and a `HashSet` by channel, and the set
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
- **Proposed.** (a) Share the channel's hash between the three reads. (b) Do
  not read history for a name the running deploy made.
- **Risk.** (a) is class 1. (b) is class 1 only if a name made in a deploy can
  never be in the state before it. That needs a ruling; I have not shown it.
- **Gains.** Every `new` channel; contracts that make many names.
- **Counter needed.** History reads per operation, and how many find nothing.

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
  COMM ledger, the cost log), four for a refund. `handle_result` makes six or
  more charges for one COMM, some of amount zero.
- **Proposed.** Enter the scopes once per evaluation where that is
  equivalent; batch a COMM's charges under one lock.
- **Gains.** Every operation, by a fixed amount. Small next to 1 to 6 unless
  the term is tiny.
- **Counter needed.** Charges and lock acquisitions per COMM.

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
