# O-6-splitter: decisions, and one decision for Meredith

Base: `4a884af60`. Ruling from Meredith, 25 Dec: build change 7 of T-8-alloc-ranking.
`Blake2b512Random` and its block are the generator of unforgeable names: consensus code.

This record cites no Glossary anchors. The STE Check and the reference checker were not run.

## Status

Built: every allocation the generator makes and throws away is gone. Its outputs are the same bit for bit.
**Not built: the state in fixed-size arrays.** That part cannot be done with nothing observable changed.
The order says to stop and escalate there. The memo is at the end of this record.

## What changed

| File | Change |
| --- | --- |
| `crypto/src/rust/hash/blake2b512_block.rs` | `compress` reads each word into an 8-byte array, not a `Vec`. `update`, `peek_final_root` and `finalize_internal` use a private `compress_into` with a slice, and make no vector. `new_from_src` keeps the vector it is given. `to_bytes` shares a private `write_bytes` with the generator. |
| `crypto/src/rust/hash/blake2b512_random.rs` | The private `new` takes its block without a second copy and reads `count_view` without a `Vec` for each word. `merge` passes its block as it is and moves its result. `to_bytes` sizes its vector once. A second test module is added. |

No field changed. No type changed. No function signature changed. `pub fn compress` keeps `&mut Vec<i64>`.
The 15 tests that were there are not touched: the text of their module is the same.

## Decisions

1. The four state vectors stay. See the memo.
2. `merge` has a branch that fills a local `blank` and never reads it. The rest of the 128-byte block after a short last group keeps the bytes of the group before it.
   I kept that. A fault planted to set those bytes to zero changes the output, and the property test catches it. See Surprises.
3. `new_from_src` kept its two edge cases: a chain value shorter than 8 panics, a longer one is cut to 8.
4. The old implementation of both files is kept whole in the test module `reference_tests`, as `old_block` and `old_random`, under `rustfmt::skip`.
5. The property tests turn off proptest's regression file.
6. A panic is an observable: for each step the test checks that both implementations panic or that neither does.

## Exit test

Run in this workspace, debug builds, counts only.

### 1. Bit-identical outputs

`cargo test -p crypto`: 97 + 27 passed, 0 failed. Four new tests:

- **Generator, property test**, 384 cases of up to 48 steps over a pool of generators:
  `create_from_bytes`, `from_bytes` on random bytes, `from_bytes` on the bytes of a pool member after truncation, after one byte is set, or with other lengths for its three vectors,
  `next`, `split_byte`, `split_short`, a path of 100 to 260 bytes, `merge` of 2 to 10, `clone`.
  After each step, old and new agree on: every field, the `Debug` text, `to_bytes`, the `Hash` value, equality with every other member of the pool, the value `next` returns, and whether the step panics.
  The bytes of each are read by `from_bytes` of the other, and the two results agree.
- **Block, property test**, 384 cases of up to 24 steps: `new_from_fanout`, `new_from_src`, `from_bytes`, `update`, `peek_final_root`, `finalize_internal`, the public `compress`,
  with messages of 0 to 300 bytes, offsets, short output buffers, and a chain value of 0 to 11 words.
- **Merge of many**: 2, 3, 4, 5, 7, 8, 9, 254, 255, 256, 257, 300, 511 and 600 children.
- **Long path**: 700 splits with `next` between, past the 112-byte path.

Ordering is not implemented for either type, so there is none to compare. `debug_str` prints and was not compared; its code is not changed.
`create_from_length` draws random bytes and was not compared; it calls `create`, which `create_from_bytes` covers.

**The tests bite.** Five faults, planted one at a time and then removed:

| Fault | Tests that failed |
| --- | --- |
| `compress` reads each word big-endian | all 4 new tests and 5 of the 15 old |
| one bit wrong in the last word of `count_view` | 3 new, 1 old |
| `merge` sets the rest of a short last group to zero | 2 new, 0 old |
| `new_from_src` keeps a chain value longer than 8 | 1 new, 0 old |
| `to_bytes` writes `hash_array` reversed | 3 new, 0 old |

### 2. The 15 existing tests

Pass. Their module is the same text as on base (`diff` gives nothing).

### 3. Nothing visible changed

`cargo check --workspace --all-targets` passes with default features and with `f1r3lang-ddl`.
One function is added, `pub(super) fn write_bytes` on the block; it is seen only inside `crypto::rust::hash`.

### 4. Counts and hashes against `M-base`

| Cells | Result |
| --- | --- |
| 25 distinct cells, 1 and 2 threads, 64 COMMs (regex 16) | all 50 rows equal: counts, event-log hash, ledger hash. 42 rows fire |
| 25 shared-channel cells, 1 thread, 16 COMMs | counts equal and ledger hash equal on all 25. 21 fire |

**The event-log hash of a shared-channel cell cannot be compared.** On `M-base` alone it differs from one run to the next in all 21 cells that fire, at 1 thread also.
So for shared cells this record shows counts and the ledger hash, and not the event-log hash.

### 5. casper's tests that pin names or state roots

Run from casper's test binary, `RUST_MIN_STACK=8388608`: 76 passed, 0 failed.

| Tests | What they pin |
| --- | --- |
| `util::rholang::runtime_spec` (2) | the state hash after a fixed term, "without hard fork", and the empty root |
| `api::preview_private_name_test` (5), `api::blocks_response_api_test::preview_private_names_is_deterministic_and_clamped` | unforgeable names as hex |
| `util::rholang::deployer_id_test` (2) | a deployer id |
| `genesis::genesis_test` (7) | genesis from fixed input |
| `util::rholang::runtime_manager_test` (48) | play and replay to the same state, with `close_block_replay_should_fail_with_different_random_seed` |
| `merging::guard_replay_block_spec` (3) | a block replays to the same root on a second validator |
| `compute_parents_post_state_regression_spec` (7), `hash_set_casper_should_compute_identical_post_states_across_validators_for_merge_blocks` | post-state of merges |

I did not run the other 1,445 casper tests, or the tests of `rholang`, `rspace++` and `models`.

### 6. Allocations for each COMM, and the size of the generator

Scratch counters of T-7, not committed. none x payload x distinct, 1,024 COMMs, play. Before is `M-base` (mean of 13 passes), after is `M-O-6` (one pass).

| Payload | Threads | Allocations before | After | Bytes before | After |
| --- | --- | --- | --- | --- | --- |
| number | 1 | 691.5 | 535.5 | 245,362 | 242,068 |
| number | 2 | 691.5 | 535.5 | 245,405 | 242,033 |
| monoid3 | 1 | 1,253.5 | 1,097.5 | 388,818 | 385,581 |
| monoid3 | 2 | 1,253.4 | 1,097.4 | 388,842 | 385,515 |

156 allocations fewer for each COMM: 23% of number, 12% of monoid3.

| Site | Before | After |
| --- | --- | --- |
| `dispatch` | 95 | 20 |
| `eval_inner` | 92 | 38 |
| `eval_new` | 24 | 7 |
| `eval_receive` | 47 | 42 |
| `eval_send` | 45 (261 for monoid3) | 40 (256) |

`size_of::<Blake2b512Random>()` is 192 bytes before and after.

## Measuring branch

`f1r3lang-ca/M-O-6`: this branch with `M-base` (`10f5d4c5b`) merged, and `scripts/bench/scaling/run-o6-splitter-imac.sh`, which is the O-5 wrapper with the names changed.
Run here with debug binaries: its flow at 64 COMMs, 2 rounds, and its stop with status 1 on a row that differs. Not run: its build step, any release build, any timing.

## Surprises

1. **`merge` does not clear the block between groups of four.** With 5 or more children whose count is not a multiple of 4, the hash of the last group takes in bytes left from the group before.
   The unused `blank` branch suggests that zero bytes were meant there. I did not compare with the Scala source. This is the node's behaviour today and O-6 keeps it bit for bit.
   It is not mine to change; it is here so that it is known.
2. `from_bytes` takes the lengths of the three vectors from the bytes it reads and checks only that the bytes are there. See the memo.
3. The event-log hash of a shared-channel cell is not stable at 1 thread on base.

## Not run

Any release build, any timing, the pre-push gate, rustfmt, casper's other tests, a node that serves a shard.

---

## Decision memo: the state in fixed-size arrays

**The question.** The order asks for the state of the generator and its block in fixed-size arrays, with nothing observable changed. Both cannot hold. Two things would change:

1. **Field types.** `chain_value`, `last_block`, `path_view` and `count_view` are public fields of public types. As arrays their types change.
   By `grep`, nothing in this workspace outside the two files reads them. Other repositories I cannot see.
2. **`from_bytes` on bytes that no generator writes.** Today `from_bytes` accepts any length for `last_block`, `path_view` and `count_view`, and `to_bytes` writes them back.
   A generator made so is used as it is: `merge` hashes a `last_block` of any length, `next` and the splits panic on some lengths and work on others.
   With arrays of 128, 112 and 16 such a generator cannot be held. `from_bytes` would have to refuse those bytes, or change them.
   Every generator that `create_from_bytes`, the splits and `merge` make has the lengths 128, 112 and 16. Only bytes from outside can have others.
   I did not trace whether bytes from another node can reach `from_bytes` before they are checked against an agreed state.

**What is left to gain.** After this branch a split is 4 allocations (was 26) and a `merge` with its two `from_bytes` about 16 (was 90).
Arrays would take most of those: about 30 more for each COMM, against the 156 taken here.
The generator would grow from 192 to about 450 bytes, and it is passed by value about 21 times for each COMM (T-8, estimated).

**Options.**

| | Option | Observable change | Cost |
| --- | --- | --- | --- |
| A | Stop here. Keep the vectors. | none | about 30 allocations for each COMM stay |
| B | Arrays. `from_bytes` on other lengths gives the default generator, as it does today for bytes that are too short. | the field types; `from_bytes` on such bytes | a rule change in consensus code, to be agreed by every node at one protocol version |
| C | Arrays for the lengths 128, 112, 16, and the old vector code kept as a second case for any other length. | the field types only (the fields become private) | the old code stays in the consensus path twice over; larger and harder to read |

**Recommendation: A.** This branch has 84% of what arrays could give, with no rule changed and a property test over malformed bytes that passes.
B is the clean design, but it changes what a node does with bytes it reads, and that is a protocol decision, not an optimization.
If B is wanted later, it should come with a trace of every path that reaches `from_bytes`, and this branch's tests carry over.
