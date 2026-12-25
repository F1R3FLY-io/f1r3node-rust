# T-7-copy-sizing: what one COMM copies on the hot path

Session B. A sizing by reading and counts, one round. Nothing is fixed and
no source is changed: the counters were scratch code on a checkout of
`f1r3lang-ca/M-all` (`c61affd28`) and were thrown away. This branch holds
this file only. This file cites no Glossary anchors. The STE Check and the
reference checker were not run. No time was taken.

A note for the record, from the manager's reading of the iMac X-1 run: the
load average was about 7 at its start, so its absolute rates may be low.

## How it was counted

- A counting global allocator in the harness binary, on only while play's
  `reducer.inj` runs. Each allocation adds its size to the site that is
  being polled at that moment.
- A site is a function whose future is wrapped so that a thread-local tag
  is set while it is polled and put back after. The innermost tag takes
  the allocation, so a site's number leaves out what the sites inside it
  allocate. The matcher runs inside the space's produce and consume and is
  counted there.
- A table of (site, size of allocation) gives what was allocated; the
  sizes are matched to `size_of` of the types.
- Cells: none x number x distinct and none x monoid3 x distinct, 1,024
  COMMs, debug build, 1 and 2 threads.

Limits, so the numbers are not read for more than they are:

- **Heap bytes only.** A term moved by value on the stack is a `memmove`
  and is not counted. The sizes of the types below say how much such a
  move is.
- **Debug build.** The number and size of allocations of terms does not
  depend on the build. The size of a boxed future may be smaller in
  release.
- The numbers at 1 and 2 threads are equal to within 0.1%; at 256 COMMs
  the same but for the space's consume (28.8 KB against 20.2 KB, a table
  that grows less often per COMM at 1,024).
- The copies are named by the size of the allocation and by reading. I
  did not attribute every allocation to a line.

## Sizes of the types

| type | bytes |
|---|---|
| `Par` | 296 |
| `Expr` | 600 |
| `Send` / `Receive` / `New` / `Match` | 360 / 656 / 376 / 352 |
| `TaggedContinuation` | 728 |
| `ParWithRandom` / `ListParWithRandom` | 320 / 144 |
| `WaitingContinuation` / `Datum` | 912 / 264 |
| `Blake2b512Random` | 192 |
| `Env<Par>` (handle) | 72 |
| `DebruijnInterpreter` (handle, 28 `Arc`s) | 272 |

So one `Expr` in a `Vec` is a 600-byte allocation and the first push to a
`Vec<Expr>` is 2,400 (capacity 4); one `Par` in a `Vec` is 296 and the
first push is 1,184.

## The whole COMM

| | number | monoid3 |
|---|---|---|
| heap bytes for each COMM | 242,900 | 386,400 |
| allocations for each COMM | 689 | 1,251 |

By kind:

| kind | number | monoid3 | allocations (number / monoid3) |
|---|---|---|---|
| boxed futures and task cells | 102,600 | 102,600 | 19 / 19 |
| environment chunks (18,976 bytes each) | 38,000 | 38,000 | 2 / 2 |
| term vectors (`Vec<Par>`, `Vec<Expr>`) | 37,100 | 146,100 | 62 / 198 |
| the rest (small: ids, random states, hashes, events, maps) | 65,200 | 99,800 | 606 / 1,032 |

## By site, ranked by bytes for each COMM

| rank | site | number | monoid3 | what it is |
|---|---|---|---|---|
| 1 | space produce (`ISpace::produce`, `ops_produce`, the matcher) | 38,500 | 106,100 | term copies: about 9 copies of the datum and about 34 of the channel; no future |
| 2 | `eval_inner` | 46,200 | 46,200 | 40,900 is futures: one 10,272-byte box for each term of a par (3 for each COMM), and the task cells |
| 3 | `eval_send` | 18,700 | 68,400 | 7,728 is the boxed future of the space's produce; the rest is about 4 copies of the datum and 8 of the channel |
| 4 | `eval_new` | 30,400 | 30,400 | one environment chunk (18,976) and one boxed `eval` future (11,024) |
| 5 | charging produce (`ChargingRSpace::produce`) | 6,800 | 33,200 | about 3 copies of the datum; 1,456 is the inner future |
| 6 | `build_env` | 20,200 | 20,200 | one environment chunk (18,976) and a `Vec<Par>` of capacity 4 |
| 7 | space consume | 20,200 | 20,000 | 7 `Vec<Par>`, 2 `Vec<Expr>`, about 20 channel copies, event and map entries |
| 8 | `eval_receive` | 17,800 | 17,800 | 8,064 is the boxed future of the space's consume; pattern and body copies |
| 9 | `dispatch` | 15,800 | 15,800 | 11,024 is the boxed `eval` future of the body |
| 10 | `generated_message_step` | 11,300 | 11,300 | one boxed `eval` future (11,024) |
| 11 | charging consume | 6,100 | 6,100 | 2,176 is the inner future |
| 12 | `consume_inner`, `produce_inner`, spawn, untagged | 10,800 | 10,800 | futures and task cells (2,528, 1,808, 1,280, 3,496) |

`monoid3 - number` is what depends on the payload: 143,500 bytes, all of
it in three sites: space produce (+67,600), `eval_send` (+49,700) and
charging produce (+26,400). Nothing on the receive side grows with the
payload in these cells.

## Each site: what is copied, and what a change would touch

### 1. The space's produce (38.5 KB / 106.1 KB)

- **Copied.** By the count of 600-byte allocations (12 for `number`, 44
  for `monoid3`, where the datum holds 5 such vectors), the datum is
  copied about 9 times in one produce. By the 32-byte allocations (69,
  two for each copy of an unforgeable channel), the channel about 34
  times. By reading, the copies that are in plain sight:
  - `wrap_result` (`ops_consume.rs`) clones the continuation, the
    channels, the patterns, and for each datum both `matched_datum` and
    `removed_datum`: two datum copies and one continuation copy for a
    datum that has just been taken out of the store.
  - `locked_produce` clones the datum out of its `Arc` to store it when
    no receive is waiting (`(*shared).clone()`).
  - `run_matcher_for_channels` copies the channel list (`channels.to_vec()`
    twice, `c.clone()` for each fetch), and the hot store's `put`,
    `remove` and `get` each copy the channel list as a map key
    (`channels.to_vec()`, `channel.clone()`).
  - The matcher builds its answer as a new `ListParWithRandom`.
  - `Produce::create` serializes channel and datum to hash them (bytes,
    not term vectors).
- **Could it be shared?** Yes. The store already keeps `Arc<Datum>` and
  `Arc<WaitingContinuation>` and has `get_data_arc` and
  `get_continuations_arc`. The copies are made where an owned value is
  asked for.
- **Signature.** `RSpaceResult { matched_datum: A, removed_datum: A }` and
  `ContResult { continuation: K, channels: Vec<C>, patterns: Vec<P> }`
  would hold `Arc`s, or the datum would be moved out. The hot store's
  maps are keyed by `Vec<C>` and `C` by value; a key behind an `Arc`, or
  keyed by the channel's hash, stops the channel copies.
- **Where it runs.** The result types are public types of `rspace++` and
  are read by the reducer (`continue_produce_process`,
  `continue_consume_process`) and by replay. The store keys are inside
  `rspace++`: local.

### 2. `eval_inner` (46.2 KB) and the other boxed futures (102.6 KB in all)

- **Copied.** No term is cloned here. Each term of a par is put in a
  10,272-byte boxed future, and each `eval` call is an 11,024-byte one
  (`eval_new`, `dispatch`, `generated_message_step`), and each
  `space.produce` and `space.consume` a 7,728- and 8,064-byte one. They
  are this large because they hold terms by value across their awaits:
  a `Par` is 296 bytes, a `Receive` 656, a `TaggedContinuation` 728, an
  `Expr` 600. Building one on the stack and moving it into its box is a
  `memmove` of its size; 19 boxes for each COMM.
- **Could it be shared?** It is not sharing that helps here. A future
  that holds a term behind a pointer (`Box`, `Arc`, or a reference) is
  smaller by the term's size, and a par of one term need not be boxed and
  spawned.
- **Signature.** `eval_send(send: Send)`, `eval_receive(receive:
  Receive)`, `eval_new(new: New, env: Env<Par>)`,
  `generated_message_step(term: GeneratedMessage)` take their term by
  value. They are private to `reduce.rs`.
- **Where it runs.** Local to the reducer, except `eval(par: Par, ..)`,
  which is public, and the two trait methods of `ISpace`, whose futures
  are boxed by `async_trait`.

### 3. `eval_send` (18.7 KB / 68.4 KB)

- **Copied.** About 4 copies of the datum and 8 of the channel. By
  reading, `eval_expr` builds a new term from the one in the send, and
  `substitute_and_charge` builds another from that, for the channel and
  for each datum, also when the term has no variable and nothing to
  evaluate, as a ground datum has not.
- **Could it be shared?** The copy can be left out: a term with empty
  `locally_free` and no expression to evaluate is its own value. To share
  it by reference count the `Send`'s `data: Vec<Par>` would have to hold
  `Arc<Par>`.
- **Signature.** Leaving the copy out is inside `eval_expr` and
  `Substitute`: no signature. Sharing would change `Send`, a generated
  protobuf type.
- **Where it runs.** The first is local. The second runs through the
  public term types of `models`, which are also what is hashed and
  stored: not a local change.

### 4. `eval_new` and 6. `build_env`: the environment (38.0 KB)

- **Copied.** `Env<Par>` is an `imbl::Vector<Par>`. Its first `push_back`
  allocates a chunk for 64 terms: 64 x 296 = 18,944 bytes and a header,
  for one bound name. `build_env` does this for each COMM's body and
  `eval_new` for each `new`. When an environment that is shared with
  other tasks is pushed to, the chunk is copied first, and each `Par` in
  it is cloned.
- **Could it be shared?** Yes: a chunk of 64 `Arc<Par>` is 544 bytes, and
  copying it is 64 reference counts, not 64 term copies.
- **Signature.** `Env<A>` (`rho-pure-eval/src/env.rs`) can keep
  `get(&self) -> Option<&A>` and `put(self, a: A)` and hold `Arc<A>`
  inside. No caller changes.
- **Where it runs.** Local to the `Env` type. `eval_var` clones the `Par`
  it reads from the environment; to stop that copy too, the value would
  have to leave as an `Arc<Par>`, and that runs through the reducer.

### 5. Charging produce (6.8 KB / 33.2 KB)

- **Copied.** About 3 copies of the datum, by the count (16 against 2
  vectors of 600 bytes). By reading, the storage rule's record and the
  measure of the stored size are made here, and `data.random_state` is
  cloned twice as the datum's id. Which statement makes each datum copy I
  did not trace.
- **Could it be shared?** Likely: the datum is passed on to the inner
  space whole, and what is kept here is an id and a size.
- **Signature.** Inside `charging_rspace.rs` and `storage_rule.rs`.
- **Where it runs.** Local. It is charging code: a change here is one to
  escalate, though it should not change a charge.

### 7. The space's consume (20.2 KB), 8. `eval_receive` (17.8 KB)

- **Copied.** In the space: the patterns and the continuation into the
  stored `WaitingContinuation`, about 20 channel copies as keys and
  joins, event-log entries. In `eval_receive`: the patterns and the body
  are built into `binds` and a `ParWithRandom`, 3 `Vec<Expr>` and one
  boxed 8,064-byte future.
- **Could it be shared?** The body of a receive is copied into the
  continuation at the receive and again out of it at the COMM
  (`wrap_result`). Behind an `Arc` it would be copied once, when the body
  is evaluated.
- **Signature.** `TaggedContinuation`'s `ParBody(ParWithRandom)` is a
  generated type. `consume_inner(binds, body: ParWithRandom, ..)` is
  private.
- **Where it runs.** Sharing the body runs through `models` and the
  `ISpace` trait's `K`. The channel keys are local to `rspace++`.

### 9. `dispatch` (15.8 KB) and 10. `generated_message_step` (11.3 KB)

- Each is one boxed `eval` future of 11,024 bytes and small pieces.
  `dispatch` also makes 64 allocations of 8 bytes and 13 of 128 for each
  COMM, which I did not trace. See 2.

## Ranking of the changes, by bytes for each COMM they reach

| rank | change | number | monoid3 | where it runs |
|---|---|---|---|---|
| 1 | Hold terms behind a pointer in the reducer's async functions, and do not box and spawn a par of one term | up to 102,600 | up to 102,600 | local to `reduce.rs`; `eval` and `ISpace`'s two methods are public |
| 2 | Stop the datum, continuation and channel copies in the space's produce: results as `Arc` or moved out, keys not copied | up to 38,500 | up to 106,100 | `RSpaceResult` and `ContResult` are public types of `rspace++`, read by the reducer and replay; the keys are local |
| 3 | `Env` holds `Arc<A>` inside | 38,000 | 38,000 | local to `rho-pure-eval/src/env.rs`, no caller changes |
| 4 | `eval_expr` and `substitute` return a ground term as it is | about 8,000 | about 58,000 | local to the reducer and `Substitute` |
| 5 | Charging produce keeps an id and a size, not copies | about 4,000 | about 30,000 | local, in charging code |
| 6 | The receive's body behind an `Arc` from receive to COMM | part of 38,000 | part of 38,000 | through `models` and `ISpace` |

"Up to" is the whole of the site: a change removes some part of it, and I
did not size the part. Ranks 1 and 3 are the two that do not grow with
the payload and are local. Rank 3 is the smallest change for its size:
one type, 38 KB and two 19-KB allocations for each COMM, and the copy of
a whole chunk of terms on a shared environment. Ranks 2 and 4 are where a
larger payload pays.

What the profile calls `memmove` is, by this reading, mostly rank 1 (a
19-times-a-COMM move of 1 to 11 KB into a box) and rank 3 (the chunk);
what it calls `malloc` and `free` is the 689 to 1,251 allocations, of
which 600 to 1,000 are the small ones of the term copies of ranks 2, 4
and 5.

## What was run and what was only read

Run: a debug build of M-all with the scratch counters; the two cells at
1,024 COMMs at 1 and 2 threads, and `number` at 256.

Not run: a release build; any timing; any change of the kinds above, so
no saving is measured, only the size of what each reaches.

Only read: `eval_inner`, the spawn of deferred dispatches, `eval_send`,
`produce_inner` and `continue_produce_process` (their copies, by `grep`),
`dispatch` and `build_env`, `ChargingRSpace::produce` (by `grep`),
`ISpace::produce`, `locked_produce`, `process_match_found`,
`wrap_result`, the hot store's interface, `Produce::create`,
`rho-pure-eval/src/env.rs`. Not read: the matcher, `Substitute`, the hot
store's bodies, the consume side line by line.
