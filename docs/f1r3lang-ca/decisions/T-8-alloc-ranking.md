# T-8-alloc-ranking: T-7 ranked again, by what costs time

Order of 25 Dec: one round, counts and reading, fix nothing. Docs only.
This branch is cut from `f1r3lang-ca/T-7-copy-sizing` (`ec2134f17`), so that it holds the record it ranks again.

This record cites no Glossary anchors. The STE Check and the reference checker were not run.

## Why

O-5 took 15% of the heap bytes of a COMM and gave about 3% of the time. The number of allocations did not move.
mimalloc made each allocation cheaper and gave 18% to 30%. So the count of allocations is the better measure, and bytes moved the second.

## How it was counted

- Build: `f1r3lang-ca/M-O-5` (`f3d6ed62f`), which is base with O-5 and the harness. Debug. O-1, O-2 and O-3 are not in it.
- The scratch counters of T-7, with three additions, none committed:
  a count at each place that spawns a task; the size of each tagged future (`size_of`);
  a backtrace taken at a chosen site and allocation size, to name what allocates.
- Cells: none x number x distinct and none x monoid3 x distinct, 1,024 COMMs, play, one pass, 1 and 2 threads.
  The task counts are equal at 1 and 2 threads. The allocation counts are equal to within 0.1.
- The backtraces were taken at 64 COMMs, 1 thread, on number.

**Counted** below means read from these counters. **Estimated** means worked out by reading the code.
Sizes of futures are from a debug build. A release build can make them smaller.

## 1. Allocations for each COMM, by site (counted)

| Site | number | monoid3 | Of which 64 bytes or less (number) |
| --- | --- | --- | --- |
| space produce (with the matcher) | 207.2 | 439.2 | 145.3 |
| space consume | 115.0 | 115.0 | 90.0 |
| `dispatch` | 95.0 | 95.0 | 74.0 |
| `eval_inner` | 92.0 | 92.0 | 57.0 |
| `eval_receive` | 47.0 | 47.0 | 28.0 |
| `eval_send` | 45.0 | 261.0 | 27.0 |
| `eval_new` | 24.0 | 24.0 | 22.0 |
| charging produce | 23.0 | 137.0 | 12.0 |
| charging consume | 16.0 | 16.0 | 9.0 |
| `generated_message_step` | 9.2 | 9.2 | 8.2 |
| `consume_inner` | 9.0 | 9.0 | 6.0 |
| `produce_inner` | 5.0 | 5.0 | 4.0 |
| `build_env` | 2.0 | 2.0 | 0.0 |
| spawn of the deferred dispatch, untagged | 2.0 | 2.0 | 0.0 |
| **All** | **691.5** | **1,253.4** | **483** |

A site leaves out what the sites inside it allocate, as in T-7.

By size, for number: 167 allocations of 32 bytes, 147 of 8 bytes, 56 of 48, 32 of 58, 30 of 64, 28 each of 24, 128 and 296, 24 of 600.
About 34 are 1,024 bytes or more; these are the boxed futures and task cells, and some vectors.

### What the small allocations are (counted by size, named by backtrace)

**The random splitter, `Blake2b512Random`.** T-7 left 64 allocations of 8 bytes in `dispatch` untraced. They are these.

| Site | 8 bytes | 128 bytes | 64 bytes | 112 bytes | Sum |
| --- | --- | --- | --- | --- | --- |
| `eval_inner`: 3 splits of the generator for each COMM | 48 | 15 | 9 | 6 | 78 of 92 |
| `dispatch`: one `merge` and the `from_bytes` calls before it | 64 | 13 | 9 | 4 | 90 of 95 |

That is 168 allocations for each COMM, the same for both payloads: 24% of number, 13% of monoid3.
The other sites that hold a generator (`eval_new`, `eval_send`, `eval_receive`) add to this; I did not count them apart.
By reading `crypto/src/rust/hash/blake2b512_random.rs` and `blake2b512_block.rs`:

- The generator has four vectors of fixed length (`chain_value` of 8 words, `last_block` of 128 bytes, `path_view` of 112 bytes, `count_view`).
  Each copy of a generator is four allocations. `new` copies `last_block` once more.
- `compress` builds a `Vec<u8>` of 8 bytes for each of the 16 words of a block: 16 allocations for each compression.
  `new` does the same for each word of `count_view`.
- One split is 26 allocations. One `merge` with its `from_bytes` calls is 90.

**Copies of terms.** In the space's produce the backtraces of the 32-, 48-, 58-, 24-, 296-, 536- and 600-byte allocations
are spread over `extract_data_candidates_using`, `extract_first_match`, `run_matcher_for_channels`, `dfs_over_matches`,
`wrap_result`, `process_match_found`, `produce_lock`, `locked_produce`, `log_produce`, `produce_counters`, the matcher's `fold_match`,
and the hot store's `get_joins` and `get_continuations_arc`. This agrees with T-7: the channel and the datum are copied in many places, a few allocations each.
In the space's consume: `locked_consume`, the hot store's `get_data_arc`, `put_continuation` and `put_join`, and the hashing of the channel list.

**The sorter.** In `eval_send` and `eval_receive` the 32-byte allocations are from `ParSortMatcher` (`sort_par_level`, `split_scored_terms`, the score tree),
from `Par::clone_with_exprs` in `eval_expr`, and from `Env::get` in `eval_var`.
For monoid3 `eval_send` goes from 45 to 261: the sorter and `eval_expr` walk and build the datum again.

## 2. Stack moves the counter did not see

### Sizes of the futures (counted, debug build)

| Future | Bytes |
| --- | --- |
| `eval` (boxed: `eval_inner` in its stack-growing wrapper) | 11,024 |
| the body of `eval_inner` | 10,200 |
| the block that `eval_inner` boxes for each term of a par | 10,240 |
| `consume_inner` | 7,392 |
| `produce_inner` | 7,256 |
| `generated_message_step` | 6,520 |
| `continue_produce_process` or `continue_consume_process` | 3,304 |
| `eval_receive` | 2,680 |
| `dispatch_inner` | 1,896 |
| charging consume / produce | 1,664 / 1,304 |
| space consume / produce | 1,344 / 984 |
| `eval_new` | 1,208 |
| `eval_send` | 848 |

Sizes of what they hold by value (counted in T-7): `Par` 296, `Send` 360, `New` 376, `Expr` 600, `Receive` 656, `TaggedContinuation` 728,
`ParWithRandom` 320, `Blake2b512Random` 192, `ListParWithRandom` 144.

### Futures moved into a box (counted as allocations; the move is estimated)

19 boxes and task cells for each COMM, 102,600 bytes (T-7). The large ones, counted here:
3 of 10,240 (one for each spawned term), 3 of 11,024 (`eval`, from `eval_new`, `dispatch` and `generated_message_step`),
one of 8,064 (the space's consume), one of 7,728 (the space's produce).
A future is built on the stack and then moved into its box. If the compiler does not build it in place, that is a move of its size: up to about 100 KB for each COMM.
I did not see whether a release build does these moves.

### Terms moved by value (estimated, by reading)

`eval_inner` puts each term of a par into a `GeneratedMessage`, which is as large as its largest case (`Receive`, 656 bytes, and a tag).
Each term is then moved about 7 times before its evaluation starts:
into the enum, into its own vector, through `flatten` into the collected vector, into the array or the boxed block,
into `generated_message_eval`, into `generated_message_step`, and into `eval_send`, `eval_receive` or `eval_new`.

| What | Moves for each COMM | Bytes each | Bytes for each COMM |
| --- | --- | --- | --- |
| the `new`, the send and the receive, as `GeneratedMessage` and then as themselves | about 21 | 360 to 664 | about 13,000 |
| the generator, passed by value beside each term | about 21 | 192 | about 4,000 |
| channel and datum into `produce`, `produce_inner`, `produce_now`, the charging space, the space | about 5 each | 296 and 144 | about 2,200 |
| binds and body into `consume`, `consume_inner`, `consume_now`, the charging space, the space | about 5 | 320 and a vector | about 1,700 |
| continuation and data into `continue_*_process`, `dispatch_or_defer`, the spawned block, `dispatch`, `dispatch_inner` | about 5 | 728 and a vector | about 3,800 |

About 60 moves of a term of 296 to 728 bytes, about 25 KB for each COMM. These are estimates; a compiler can join some of them.
The moves of futures into boxes are about four times this in bytes.

## 3. Tasks for each COMM (counted)

| Where | Tasks for each COMM |
| --- | --- |
| `eval_inner`: the `new`, as one term of the par of 1,024 | 1 |
| `eval_inner`: the send and the receive, the two terms of the body of the `new` | 2 |
| `spawn_deferred_dispatch`: the body of the COMM | 1 |
| `join_comm_tasks` | 0 |
| **All** | **4** |

- **For a par of one term: none.** `eval_inner` already runs a par of one term in place. It did so 1,025 times in 1,024 COMMs.
  1,024 of these come from a step inside `generated_message_step` that I did not trace; each is one 11,024-byte box and no task.
- `eval` was called 3,074 times: 1,024 on a par of no term, 1,025 on one term, 1,024 on two, 1 on the par of 1,024.
- The fourth task is the deferred dispatch. In these cells the body is `Nil`, so the task evaluates a par of no term.
  It still merges the generators (90 allocations), boxes one `eval` future and takes one task cell: 97 allocations for each COMM in `dispatch` and the spawn.
  A body that is `Nil` is the benchmark's body. A real body needs the merge.
- Each of the 3 tasks of `eval_inner` is spawned as a pointer to its boxed block (16 bytes); the block is the 10,240-byte box.

T-7's change 1 said "do not box and spawn a par of one term". That part is already so. I was wrong to list it.

## 4. The changes ranked again

By allocations removed for each COMM. "Up to" is the whole of the site; a change removes a part of it that I did not size.

| Rank | Change (T-7 number) | Allocations, number | Allocations, monoid3 | Moves | Where it runs |
| --- | --- | --- | --- | --- | --- |
| 1 | 2: stop the copies in the space's produce | up to 207 | up to 439 | few | result types are public in `rspace++`; keys are local |
| 2 | 4: `eval_expr`, `substitute` and the sorter leave a ground term as it is | up to about 55 (`eval_send` and `eval_receive` without their boxes and generators) | up to about 270 | none | local to the reducer, `Substitute` and the sorter's caller |
| 3 | 5: charging produce keeps an id and a size | up to 23 | up to 137 | none | local; charging code, so to escalate |
| 4 | 1: terms behind a pointer in the reducer's async functions | at most 19 (the boxes; a pointer for each term adds some back) | the same | most of the estimated 25 KB of term moves, and smaller boxes | local to `reduce.rs`; `eval` and two `ISpace` methods are public |
| 5 | 6: the receive's body behind an `Arc` | not sized: the body here is `Nil` | the same | none | through `models` and `ISpace` |

Change 1 was first by bytes and is fourth by allocations. Change 2 is first on both payloads. Changes 4 and 5 count on a large payload and little on a small one.

### A change that T-7 did not list

**7: the random splitter without heap allocation.** Fixed arrays in place of the four vectors, and no `Vec<u8>` for each word in `compress` and `new`.

- Removes 168 allocations for each COMM that are counted (`eval_inner` 78, `dispatch` 90), for every payload, and more at the sites not counted apart.
  For number that is second only to the whole of the space's produce, and unlike that it can be removed whole.
- Moves: the generator grows from 192 bytes to about 450 when its vectors are held in place, so each of its about 21 moves by value costs more. `path_view` and `last_block` could stay behind one shared allocation if that shows.
- Touches `crypto/src/rust/hash/blake2b512_random.rs` and `blake2b512_block.rs` only. Its fields are public, but by `grep` nothing outside those two files reads them. The file has 15 tests.
- It is the generator of unforgeable names. Every value it gives must be the same bit for bit, and `to_bytes` and `from_bytes` must keep their format. It does not change a charge. It is consensus code: to escalate before it is built.

## Which single change I would build next

Change 7, the random splitter.

- It removes the most allocations that can be removed whole: 168 of 691 (number) and of 1,253 (monoid3), the same for every payload.
- It is local to two files of one crate, with no caller change expected.
- It can be shown as O-5 was: its 15 tests, a property test against the old implementation kept in the test module (every public method, on random splits, merges and round trips through bytes),
  and counts and both hashes equal to `M-base` on every T-1 distinct cell. The event-log hash covers the names it makes.
- By the mimalloc result, where 691 cheaper allocations gave 18% to 30%, removing a quarter of them is worth more than O-5 was. This is an estimate, not a measurement.

If the generator is not to be touched, the next is change 4 for a large payload (local, up to about 270 allocations on monoid3) and change 2 for both payloads (larger, but through public types of `rspace++`).

## What was run and what was only read

- Run: the counters above on `M-O-5`, debug, at 1,024 COMMs for the counts and at 64 for the backtraces.
- Read: `reduce.rs` (`eval`, `eval_inner`, the spawn helpers, the signatures on the COMM path), `blake2b512_random.rs`, `blake2b512_block.rs`.
- Not read: the matcher, `Substitute`, the sorter, the charging space. Their rows above rest on counts and backtraces, not on reading.
- Not run: any release build, any timing.
