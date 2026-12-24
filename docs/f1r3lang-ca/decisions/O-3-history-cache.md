# O-3: the history caches of the hot store do not sweep their shards

Session Q, 2026-12-24. Branch `f1r3lang-ca/O-3-history-cache`, from
`f1r3lang-ca/integration` at `4a884af60`. It does not hold O-1, so that
the two can be timed apart.

This log cites no Glossary anchors. The STE Check and the reference checker
were not run. No time was taken in the session workspace: every number
below is a count.

## The ruling

Meredith, 2026-12-24: the fix is approved. Locking only. If any result
changes, stop and escalate. No result changed.

## What was wrong

The O-1 record has the finding. In short, `InMemHotStore` keeps three
`DashMap` caches of what it read from the history store.

- Each fill called `enforce_history_cache_bounds`, which called
  `DashMap::len` on all three. `len` takes the read lock of every shard.
- Each fill read the history store inside `DashMap::entry`, under the
  write lock of the key's shard.

So a fill for one channel waited on a fill for any other channel.

## What was built

All in `rspace++/src/rspace/hot_store.rs`.

- **Three atomic counters of entries**, beside the three counters of
  items that were there. `enforce_history_cache_bounds` reads six atomic
  numbers and takes no lock unless a cache is at its bound.
- **The history store is read outside the shard lock.** A fill looks the
  key up under the shard's read lock. On a miss it reads the history
  store with no lock held, then takes `entry`. If the entry is vacant it
  counts and inserts. If another worker filled it in between, it returns
  that worker's value and counts nothing.
- **A clear subtracts what it removes.** The three caches are cleared
  with `retain(|_, _| false)`, which is what `DashMap::clear` does, and
  each removed entry is taken off the two counters as it goes.
- **The gauges read the counters**, not `len`.

## Why no result changes

- **What a fill returns is what the history store holds.** The cache is
  filled from `history_reader_base` alone and never written from the hot
  maps. A hot store has one history reader for its life. So a cached value
  and a fresh read are the same value, with a cache, without one, and at
  any moment a cache is cleared. The existing test
  `history_cache_eviction_is_transparent_to_reads` holds this.
- **A second fill of one key is harmless.** Two workers that miss the same
  key both read the history store and get the same value. One inserts;
  the other returns the inserted value. The entry is counted once.
- **In one thread the counters equal `len` at every step**, so the caches
  clear at the same calls as before. A test checks it after each of 1,543
  keys.

## The bound still holds

The bound is 512 entries for each cache (and 8,192 items).

- **A counter is never below the number of entries by more than the
  clears in flight.** A fill adds to the counter before it inserts, under
  the shard's write lock. A clear takes an entry off the counter as it
  removes it, under that lock.
- **A fill inserts only if it saw a counter below 512.** So a cache holds
  at most 511 entries plus one for each worker that passed the check at
  the same moment. That is the bound the `len` version gave.
- **While a clear runs, the counter falls entry by entry**, as `len` did
  shard by shard.

A first version set the counters to zero before the clear. A test showed
a cache at 942 entries with eight threads: new entries were counted from
zero while the old ones were still being removed. That version was not
committed.

## Tests

In `hot_store.rs`, module `behavior_tests`:

- `the_entry_counters_are_the_numbers_of_entries_and_the_bound_holds`:
  one thread, 1,543 keys; after each key each counter equals `len`, the
  item counters equal the items, and no cache is above 512.
- `a_key_that_is_cached_is_not_read_from_the_history_store_again`.
- `a_second_fill_of_a_key_from_another_thread_counts_the_entry_once`:
  eight threads fill the same 500 keys three times; each cache ends with
  500 entries and a counter of 500.
- `the_bound_holds_while_many_threads_fill_and_the_caches_clear`: eight
  threads, 6,000 keys each; no counter passes 512 plus 16, and at the end
  each counter equals `len`. Twelve runs of twelve.

## Exit test

The harness of `T-4-compile-split` at `10892cd69` was built in a scratch
checkout as it is ("before") and with the commit of this branch picked on
top ("after"). Nothing of that is on this branch. Debug build, `--counts`.
This host has two cores; `--threads 10` gives ten workers on them.

A `--counts` row holds: whether the run is valid, COMMs, guard decisions,
events of the play log, phlo, ledger cells, surfaces and work phlo. A run
is valid when replay uses every recorded event and replay's cost and tally
equal play's. The row does not hold the events themselves.

| Cells | Runs after | Result |
| --- | --- | --- |
| Distinct, all 25 cells, 1 and 10 threads, 64 COMMs (16 for `regex`) | 150 | Every row identical to before, and across runs |
| Distinct, 6 cells, 1 and 10 threads, 768 COMMs | 36 | Every row identical to before, and across runs |
| One channel, all 25 cells, 1 thread, 16 COMMs | 75 | Every row identical to before |
| One channel, all 25 cells, 10 threads, 16 COMMs | 75 | Valid, COMMs, events, ledger cells and surfaces identical; phlo and decisions vary by schedule with either binary |

The cells of 768 COMMs are `none`, `true` and `structural` on `number` and
`monoid3`. They are there because the caches do not reach their bound at
64 COMMs. At 768 each cache clears three times in a run; that was counted
at `10892cd69` with scratch counters that are not committed.

"Before" is the rows of the O-1 exit test for the 25 cells, from the same
binary. The before rows of the 768 cells were run here.

### Suites

On this branch:

- rspace, every test target: the library tests 215 passed, 1 ignored
  (12 of them in `hot_store`); `hot_store_spec` 47; the combined target
  `mod` 196 passed, 3 ignored; `storage_actions_test` 41;
  `replay_rspace_tests` 24; `export_import_tests` 17;
  `reporting_rspace_tests` 10; `state_walk_tests` 7;
  `cold_store_compression` 7; `export_start_path_spec` 3;
  `cold_gc_retention_memory_spec` 1; `concurrent_rspace_test` 1 passed,
  3 ignored.
- rholang, feature `f1r3lang-ddl`: the library tests 1,575 passed, 3
  ignored; `guard_comparison_spec` 22, `guard_replay_spec` 16,
  `guard_seal_spec` 17, `guard_arrival_spec` 7,
  `guard_replay_commit_spec` 3, `expression_guard_fixed_point_spec` 3,
  `where_guard_spelled_leaf_spec` 1, `f1r3lang_where_e2e` 21,
  `seal_record_spec` 20, `seal_wiring_spec` 9, `hash_seal_spec` 11,
  `storage_left_in_space_spec` 5, `delta_sigma_spec` 8.

Not run: casper, the node, and any timing.
