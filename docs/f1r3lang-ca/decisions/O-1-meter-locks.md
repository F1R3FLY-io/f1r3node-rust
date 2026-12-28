# O-1: the meter takes no process-wide lock for each charge

Session Q, 2026-12-23. Branch `f1r3lang-ca/O-1-meter-locks`, from
`f1r3lang-ca/integration` at `4a884af60`.

This log cites no Glossary anchors. The STE Check and the reference checker
were not run. No time was taken in the session workspace: every number
below is a count.

## The order

The profile of the iMac at `10892cd69` (`number` x `distinct`, 10 threads)
names four places that the workers share. This branch does three things,
one commit each.

1. The storage rule: no process-wide mutex on the hot path.
2. The meter state, the meter log and the COMM ledger: the same.
3. The spin inside the hot store: found and reported, not fixed.

No charge and no recorded order is changed.

## 1. The storage rule (`3a91db42f`)

Before: `CostManager.storage` was `Arc<Mutex<Option<LeftInSpace>>>`. Every
consume locked it three times and every produce five times, and every COMM
locked it once more for each datum and continuation it took.

Now:

- **The switch is read without a lock.** `storage` is an
  `ArcSwapOption<storage_rule::Shared>`. `charges_storage_left_in_space()`
  is one load.
- **The table is in 64 shards by item id.** `Shared::with(id, f)` locks the
  one shard that holds `id` and runs `f` on that shard's `LeftInSpace`. The
  type `LeftInSpace` and its ten methods are not changed.
- **Which run sets the rule is not changed.** `charge_storage_left_in_space`
  has the same callers. It puts a new empty table in place, as before.

Why the answers are the same:

- **Each method of `LeftInSpace` reads and writes the entries of one id.**
  `removed_datum` reads `data[id]` and `taken[id]`. `left_datum` reads
  `taken[id]` and `data[id]`. `datum_payer` reads `data[id]` and
  `announced[id]`. No method names two ids.
- **Each caller makes one call for one id under the lock.** There are eight
  calls, all through `with_rule` in `charging_rspace.rs`. None held the old
  guard across two calls.
- **So the table is a product over ids**, and two calls on two ids commute.
  A shard lock makes each call atomic for its id, which is all the one
  mutex gave to a call. The order of two calls on the same id was decided
  by the mutex before and is decided by the shard's mutex now.

Tests in `storage_rule.rs`: 20 sequences of 4,000 random steps on 150 ids
give the same answers through the shards as on one table; eight threads,
each on its own ids, get the answers of a table of their own.

## 2. The meter state, the meter log and the ledger (`8f559c594`)

### The state

Before: `state: Mutex<Cost>` and `credits: Mutex<i64>`. Every charge locked
`state`, a gated charge too, only to read that phlo is left.

Now: `left: AtomicI64` and `credits: AtomicI64`.

| Charge | Before, under the lock | Now |
| --- | --- | --- |
| Any, phlo left is below 0 | error, nothing counted | the same, from one load or from the update |
| Gated | reads only | one load |
| Refund (below 0) | adds to credits | one load, then an atomic add to credits |
| Zero | no change | one load |
| Above 0 | subtracts; out of phlo if the result is below 0 | one atomic update: subtract if not below 0 |

Each row is one atomic step on `left`. So the charges are in one order, as
under the lock, and exactly one charge passes the limit: it is counted and
logged and returns the error, and each charge after it is not counted.

`set` and `get` keep the name of the limit under a small mutex. They are
not on the hot path. `left()` is new and reads the number alone; the two
hot callers of `get().value` use it.

**One condition, checked in a debug build.** `set` writes the limit and
then clears the credits. A refund that runs at the same moment as a `set`
can now land on either side of it. Before, the lock put it on one side.
`set` has four callers (`interpreter.rs:113`, two in `rho_runtime.rs` at
boot, `runtime.rs:1281`), each before an evaluation starts.

`DebruijnInterpreter::inj` now holds `CostManager::running()` for the time
of the reduction, and `set` has a debug assertion that no evaluation is
running. A release build does not check.

### The log

Before: one `Mutex<VecDeque<Cost>>` of at most 1,024 entries.

Now: 64 shards, one for each thread by a thread-local slot. A charge locks
its thread's shard, takes the next number from one atomic counter, and
appends. `get_log` locks every shard, merges by number and keeps the last
1,024.

**Which orders are observable, and why they are kept:**

- **The order of the log.** The log is the charges in the order of their
  numbers. If one charge returned before another began, its number is
  lower. That is the property the mutex gave: the order of two charges
  that overlap in time was not defined before and is not now.
- **The order of the charges of one task is exact.** They do not overlap,
  so their numbers rise, on whichever threads the task ran.
- **Which entries the bound keeps.** A shard drops its oldest entry when
  it holds 1,024. That entry has 1,024 higher numbers after it in its own
  shard, so it is not among the last 1,024 of the whole log.
- **A read sees no gap.** The number is taken while the shard is locked,
  and `get_log` holds every shard. So each number given out is in a shard
  when the log is read.

**Who reads the log.** `RhoRuntimeImpl::get_cost_log` and nothing else in
`rholang/src`, `casper/src` or `node/src`. Its callers are tests and
harnesses. Replay does not read it.

### The ledger

Before: one `Mutex<LedgerState>` for everything. `on_work_of` ran once for
each ungated charge and each gated charge outside a firing.

Now:

- **`on_work_of` is in 64 shards by thread.** Each shard holds the sums by
  record and the sum for no seal. `take_work` locks the ledger and every
  shard, folds them as before, and clears them. `reset` does the same.
- **`on_comm_between` locks once, not twice.** It counted the COMM under
  one lock and its surfaces under a second. Both are now under one.
- **Not changed:** `on_comm`, the box car and its batches, `on_work`,
  `take`, `take_surfaces`. They run once for each COMM, not for each
  charge. See "Still shared".

**The ledger has no observable order.** `take_work` gives a map sorted by
surface, and each value is a sum. The sum by shards equals the sum in one
place unless a running total leaves the range of `i64`, where the
saturating add would stop it at a different point. That needs 2^63 phlo
in one tally. Each of these sums is now a checked addition with a debug
assertion. A release build saturates, as before.

**The batches are not touched.** Their order comes from `pending` under
the ledger's own lock, as before.

### Tests

In `accounting/mod.rs`, module `order_tests`:

- **Against a model of the old meter.** 5,000 random charges, five limits
  from 0 to `i64::MAX`: the result of each charge, phlo left, credits, the
  log and the ledger's tally equal those of a model of the one-lock meter.
- **The log in order across threads.** 4,000 charges, handed one at a time
  to one of six threads: the log is the last 1,024 in the order given.
- **Sums across threads.** Eight threads, 20,000 charges each, under three
  seals and no seal: phlo left, credits and the tally for each seal equal
  the sums.
- **One charge passes the limit.** Eight threads charge 7 against 1,000:
  142 charges are within, the 143rd is counted, logged and refused, and no
  other is counted.

## 3. The spin inside the hot store

Found by reading and by counts. Not fixed.

- **Which lock.** A shard lock of a `DashMap`. `InMemHotStore` keeps three:
  `history_cache_continuations`, `history_cache_datums` and
  `history_cache_joins`. A `DashMap` shard lock that is held spins and then
  calls `thread::yield_now` (`parking_lot_core::SpinWait::spin`). On macOS
  that is `swtch_pri`. The five state maps of the hot store use
  `std::sync::RwLock`, which does not yield in this way.
- **Who holds it.** A worker that fills a cache entry.
  `get_data_from_history_store` and its two siblings call
  `DashMap::entry`, which takes the shard's write lock, and read the
  history store **inside** it (`history_reader_base.get_data` in the
  vacant arm).
- **Who waits, and why distinct channels contend.** Each of the three
  fill functions first calls `enforce_history_cache_bounds`, which calls
  `DashMap::len` on all three caches. `len` takes the read lock of **every
  shard** of the map and adds up. So a fill for one channel waits on a
  fill for any other channel, in any of the three caches. The key does
  not matter. The comment on that function says "O(1): read atomic
  counters"; the entry counts are not read from counters.
- **A channel that is new always fills.** Its first touch finds nothing in
  the hot map, so each of data, continuations and joins goes to the
  history cache once and stores an empty entry.

Counts, `none` x `number` x `distinct`, 256 COMMs, play and replay
together, at `10892cd69` with scratch counters that are not committed:

| | 1 thread | 10 threads |
| --- | --- | --- |
| Calls of `enforce_history_cache_bounds` | 2,424 | 2,385 |
| History reads under a shard write lock: continuations | 768 | 755 |
| The same: data | 888 | 875 |
| The same: joins | 768 | 755 |
| Bulk clears | 0 | 0 |

The counters are read by a thread every 50 ms, so the last few may be
missed at 10 threads. 120 of the data reads are the boot of the runtimes.

So each COMM costs about nine fills. Each fill is one history read under
a write lock and three sweeps of every shard. A `DashMap` has four shards
for each core, rounded up to a power of two: 64 on ten cores. That is
about 9 x 3 x 64 = 1,700 shard read locks for each COMM.

A cache also clears itself, under the write lock of every shard, when it
holds 512 entries. A run of 1,024 distinct channels passes that several
times in each cache. Width 1,024 overflows the stack of the debug build
here, so that was not counted.

**What a fix would be.** Keep the entry counts in atomic counters, as the
item counts already are, and read the history store outside the shard
lock. Neither changes what the hot store returns. Not built: the order is
to report first.

## Still shared

- **`on_comm_between`:** one lock of the whole ledger for each COMM.
- **The log's counter:** one atomic add for each charge. All workers write
  the same cache line.
- **A firing's own lock** (`membrane::Firing`), for gated charges inside a
  firing. Not in the profile's list and not read here.

## The lock probe columns

`Site::CostState` has no lock now, so its column in a build with
`scaling-probes` reads 0. `Site::CostLog` and `Site::CommLedger` count the
shard locks.

## Exit test

The harness of `T-4-compile-split` at `10892cd69` was built twice in a
scratch checkout: as it is ("before"), and with the two commits of this
branch picked on top ("after"). Nothing of that is on this branch. Debug
build, `--counts`, 64 COMMs for each cell and 16 for `regex` and for one
channel. This host has two cores; `--threads 10` gives ten workers on
them.

A `--counts` row holds: whether the run is valid, COMMs, guard decisions,
events of the play log, phlo, ledger cells, surfaces and work phlo. A run
is valid when replay uses every recorded event and replay's cost and tally
equal play's. Refunds are inside phlo. **The row does not hold the events
themselves**, so "event log identical" is shown here as the same number of
events and a replay that uses each one.

### Distinct channels

All 25 cells, 1 and 10 threads, five runs with each binary: 500 runs.

- **Every row is identical before and after**, and identical across the
  five runs, in all 50 cell-and-thread pairs.
- 21 cells fire and 4 do not, as in the T-1-throughput record. The 4 give
  the same refusal before and after.

### One channel

All 25 cells, 1 and 10 threads, three runs with each binary: 300 runs. On
one channel the decisions and the phlo depend on the schedule, as the
T-1-throughput record found.

- **At 1 thread every row is identical** before and after, in all 25
  cells.
- **At 10 threads** the parts that do not depend on the schedule are
  identical in all 25 cells: valid, COMMs, events, ledger cells, surfaces.
  Phlo and decisions vary from run to run with either binary.

### Suites

On this branch, feature `f1r3lang-ddl`:

- The rholang library tests: 1,581 passed, 3 ignored.
- Guard: `guard_comparison_spec` 22, `guard_replay_spec` 16,
  `guard_seal_spec` 17, `guard_arrival_spec` 7,
  `guard_replay_commit_spec` 3, `expression_guard_fixed_point_spec` 3,
  `where_guard_spelled_leaf_spec` 1, `f1r3lang_where_e2e` 21.
- Seal: `seal_record_spec` 20, `seal_wiring_spec` 9, `hash_seal_spec` 11.
- Storage: `storage_left_in_space_spec` 5, `delta_sigma_spec` 8.
- The combined rholang target `mod`, which holds the cost accounting
  spec: 439 passed, 1 ignored.
- casper `v6`, with the CA-33 file: 158 passed, 9 ignored.

CA-33 and CA-30 are not on the integration branch. Their test files were
copied from `F-ca-33-refund-race` at `e19f61dd` for the run and removed.

- `ca_33_refund_account_spec`: 4 passed, five runs of five.
- `ca_33_refund_race_spec` (casper): 2 passed, in the `v6` run above.
- `ca_30_seal_search_accounts_spec`: 1 passed and 2 failed, by design,
  with the figures of the CA-30 record (228 and 270; 126 and 803).

Not run: the node, and casper tests outside `v6`.
