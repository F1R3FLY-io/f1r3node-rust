---
status: proposed
---

# RSpace Concurrency Roadmap

## Objective

Record how RSpace keeps an [atomic COMM](../Glossary.md#atomic-comm) correct under concurrency, and where the design can scale further.
Compare the regular train with the Protocol 7 line.
Define the concurrency contract that a virtual machine other than the Rholang interpreter must meet to use RSpace.
A WebAssembly (WASM) machine is the worked example.

This document is aspirational.
It ranks opportunities and proposes measurements.
It does not schedule work, and it does not change behavior.

## Status

This design is a proposal for maintainer review.
No opportunity in it has a measurement yet. See [Benchmarks](#benchmarks) and [Decisions](#decisions).

## Sources

The analysis is a code reading of two revisions.

| Line | Branch | Revision |
| --- | --- | --- |
| Regular train | `dev` | `85539c6617` |
| Protocol 7 line | `ca-canary` | `930b2dd181` |

All paths in this document are relative to the repository root at the Protocol 7 revision.

## Result

A COMM does not need a global lock.
RSpace must make each COMM atomic over its join closure only.
The join closure of a channel is that channel and each channel that shares a waiting join with it.
RSpace locks the join closure and no other channel.

Isolation between deploys and between blocks does not use locks.
It uses separate runtimes that start from the same state, and a merge that rejects one side of each conflict.

Some locks do cover a complete runtime.
They protect records of the work, not the match itself.
Those locks are the scaling limit that this roadmap examines.

The diagram shows the scope of each lock on the Protocol 7 line.
A lock in the runtime group stops all tasks of one runtime.
A lock in the channel group stops only the tasks on the same join closure.

```mermaid
flowchart TB
    subgraph block["Block: no lock, isolation by state and merge"]
        gate["Gate admits envelopes"] --> runs["Parallel envelope runs, one runtime each"]
        runs --> merge["Merge rejects conflicts"]
    end

    subgraph runtime["One runtime: locks that stop all tasks"]
        tasks["Evaluator tasks, one for each parallel branch"]
        cost["Cost state, credits, cost log"]
        ledger["COMM ledger"]
        log["Event log"]
        replay["Replay data"]
        checkpoint["Checkpoint mutex, after the tasks end"]
    end

    subgraph channel["Join closure: locks that stop related tasks only"]
        phaseA["Phase A stripes, 4096"]
        phaseB["Phase B stripes, 4096"]
        shards["Hot store shards, 256 for each map"]
    end

    runs --> tasks
    tasks -->|each charge| cost
    tasks -->|each charge| ledger
    tasks -->|produce or consume| phaseA
    phaseA --> phaseB
    phaseB --> shards
    phaseB -->|each record| log
    phaseB -->|each replayed COMM| replay
    tasks --> checkpoint
```

## Baseline

The regular train and the Protocol 7 line share this structure.
The files `rspace++/src/rspace/striped_locks.rs` and `rspace++/src/rspace/rspace/locks.rs` are identical on both lines.

### Channel locks

RSpace holds 4096 mutexes in each of two phases.
A channel selects its mutex by the channel hash modulo 4096.

| Operation | Phase A | Phase B |
| --- | --- | --- |
| `consume` on channels `c1..cn` | The stripes of `c1..cn` | The same stripes |
| `produce` on channel `x` | The stripe of `x` | The stripes of each channel in a join on `x` |

A `produce` reads the joins on `x` after it holds phase A.
A `consume` that adds a join on `x` must hold phase A on `x`.
Thus the join list cannot change between the read and phase B.

Two sends that can complete the same join lock the same phase B stripes.
Thus one send sees the result of the other.
They cannot miss the match, and they cannot remove the same data.

The diagram shows two sends that together complete one join on channels `x` and `y`.
Without phase B, each send could store its datum before it sees the other, and the match would not occur.

```mermaid
sequenceDiagram
    participant S1 as Send on x
    participant S2 as Send on y
    participant A as Phase A stripes
    participant B as Phase B stripes
    participant H as Hot store

    S1->>A: lock x
    S2->>A: lock y
    S1->>H: read the joins on x
    H-->>S1: join of x and y
    S2->>H: read the joins on y
    H-->>S2: join of x and y
    S1->>B: lock x and y
    S2->>B: lock x and y, wait
    S1->>H: no datum on y, store the datum on x
    S1->>B: release
    B-->>S2: locks acquired
    S2->>H: datum on x found, remove the data and the continuation
    S2->>B: release
```

Each phase sorts its stripe indexes and removes duplicates.
No caller requests a phase A lock while it holds a phase B lock.
Thus the locks cannot deadlock.

### Data store

The hot store keeps five maps.
Each map has 256 shards, and each shard has a reader-writer lock.
A checkpoint takes one mutex for the complete store.
The checkpoint runs after all parallel branches of a deploy end.

### Serialization points

These locks cover a complete runtime on the path of each operation.

| Lock | File | Held for |
| --- | --- | --- |
| Event log | `rspace++/src/rspace/rspace/trace_log.rs` | Each produce, consume, and COMM record |
| Replay data | `rspace++/src/rspace/replay_rspace.rs` | Each replayed COMM |
| Cost state | `rholang/src/rust/interpreter/accounting/mod.rs` | Each charge |
| Cost credits | `rholang/src/rust/interpreter/accounting/mod.rs` | Each refund |
| Cost log | `rholang/src/rust/interpreter/accounting/mod.rs` | Each charge, when the log is on |

The evaluator starts one task for each parallel branch.
Each task charges [cost accounting](../Glossary.md#cost-accounting) and writes the event log.
Thus branches on unrelated channels still meet at these locks.

## Comparison

| Area | Regular train | Protocol 7 line |
| --- | --- | --- |
| Channel locks | Two-phase stripes | Identical |
| Hot store and history | Sharded maps, checkpoint mutex | Identical |
| Deploys in a block | One at a time on one runtime | Parallel runs on pooled runtimes, then a merge |
| Accounting locks | State, credits, log | Adds the COMM ledger, the storage rule, the membrane meter, and three seal caches |
| Lock measurement | Metric counters on the history locks | Adds `shared/src/rust/lock_probe.rs` on five sites |
| Scaling harness | None | `bench_par_scaling`, `scaling_report`, `run-l1-sweep.sh` |

### Block execution

On the regular train, `casper/src/rust/rholang/runtime.rs` plays the deploys of a block in sequence.
Concurrency exists only between the parallel branches of one deploy.

On the Protocol 7 line, `casper/src/rust/v6/executor.rs` does this:

1. A gate admits or refuses each envelope against the state before the block.
2. Each admitted envelope runs as a task on its own runtime. All runtimes start from the same state.
3. A configured worker count limits the number of concurrent runs.
4. A merge combines the effects and rejects conflicts.

This adds a second level of parallelism without a new lock on the COMM path.
The pools of idle runtimes have a mutex, but a run holds it only to take or return a runtime.

### Accounting

The Protocol 7 line adds a COMM ledger with one mutex for each runtime.
The ledger counts COMM events and work for each funding surface.
The line also adds seal records and three caches behind reader-writer locks.

A charge on the Protocol 7 line can take the cost state lock, the COMM ledger lock, and the cost log lock.
Thus the accounting path has more serialization than the regular train has.

### Measurement

The lock probe counts acquisitions, contended acquisitions, and wait time for five sites:
`cost_state`, `cost_log`, `comm_ledger`, `event_log`, and `replay_data`.
The probe compiles to a plain lock unless the `scaling-probes` feature is on.

The L1 sweep runs `bench_par_scaling` once for each point, on a fixed set of cores.
It has three workloads (antichain, fan-out, fork-collect), four seal forms, three meters, and two modes.
The [seal-interning throughput soak](seal-interning-throughput-soak.md) uses the sweep as supporting evidence.

## Concurrency contract

This section states what RSpace gives to a virtual machine and what it needs from one.
The contract is the base for a second machine.

### What RSpace gives

1. **Atomicity.** A COMM removes its data and its continuation as one step over the join closure.
2. **Isolation by state.** A runtime starts from a state root. Its effects stay in that runtime until a checkpoint.
3. **A trace.** Each produce, consume, and COMM goes into an event log by content hash.
4. **Replay.** A replay runtime accepts only the COMM events that the trace contains.
5. **Merge.** The merger finds conflicts between two traces and rejects one side.

RSpace is generic over four types: channel, pattern, data, and continuation.
RSpace does not read a continuation. It stores the continuation and returns it at a COMM.

### What RSpace needs

| Obligation | Source in the code |
| --- | --- |
| A channel has a stable hash and a total order | The bounds on the channel type in `rspace++/src/rspace/rspace.rs` |
| All four types have a canonical serialization | The same bounds. The trace and the history store hash the bytes |
| The matcher is a pure function of pattern and data | The `Match` trait in `rspace++/src/rspace/match.rs` |
| The matcher gives a size for each pattern, datum, and guard | The same trait. The search charge uses the sizes |
| The commit guard is a pure function of the matched data | `check_commit` in the same trait |
| A continuation can run in a new task, in any order with its siblings | The evaluator starts one task for each parallel branch |

A machine that meets these obligations gets the channel locks, the trace, replay, and merge without a change to RSpace.

### What is specific to Rholang today

These parts sit between RSpace and the interpreter, and a second machine cannot use them as they are.

- The charging space in `rholang/src/rust/interpreter/storage/charging_rspace.rs` has Rholang types in its interface.
- Cost accounting and seal records are part of the interpreter crate.
- `RSpaceAccountingObserver` in `rspace++/src/rspace/rspace_interface.rs` is a neutral hook, but no production observer uses it.
- The sweep of trapped channels and the pinned roots assume Rholang unforgeable names.

### A WASM machine as the example

| Contract item | Possible WASM mapping | Open point |
| --- | --- | --- |
| Operations | Host functions for produce, consume, and install | The byte interface for the four types |
| Continuation | A module hash, an export name, and captured bytes | Storage and garbage collection of modules |
| Matcher | A host matcher on a neutral data model | One model for both machines, or a bridge between two |
| Cost | Fuel in the machine, converted to the same unit as a charge | The exchange rate between fuel and the existing unit |
| Determinism | No threads, no host clock, canonical floating-point results | The permitted host function list |
| Parallelism | One instance for each continuation | Instance start cost against task start cost |

A WASM instance has one thread.
Thus the machine gets its parallelism from many instances, one for each continuation.
The channel locks already serve that model, because each instance calls produce and consume as an independent task.

A COMM between a Rholang send and a WASM receive needs one data model for both.
That decision has the largest effect on this roadmap. See [Decisions](#decisions).

PR #472 integrates a second language through a different route.
This roadmap does not assess that work.

## Opportunities

Each row is a hypothesis.
A row moves into a plan only after a measurement shows that its lock limits throughput.

| ID | Lock | Proposal | Constraint |
| --- | --- | --- | --- |
| O1 | Event log | A buffer for each task, combined when the log is taken | Show that replay and merge do not depend on the order between tasks |
| O2 | Cost state | An atomic counter, or a budget lease for each branch | The point of exhaustion must stay the same for play and replay |
| O3 | Cost log | A buffer for each task, or off outside diagnosis | None for consensus. The log is diagnostic |
| O4 | COMM ledger | A shard for each funding surface, folded at the tally | The tally must stay equal |
| O5 | Replay data | Stripes by event hash, as the produce counter has | Removal of a COMM touches more than one key |
| O6 | Channel stripes | Measure collisions and wide joins before a change | Lock order must stay total |
| O7 | Block execution | Schedule envelopes by their channel footprint to lower the conflict rate | The footprint of a run is not known before the run |
| O8 | Machine boundary | A neutral charging and metering port between RSpace and a machine | The Rholang path must keep its charges byte for byte |

O1 to O5 remove serialization inside one runtime.
O6 examines the channel locks themselves.
O7 examines the conflict rate between the envelopes of one block.
O8 is the base for a second machine.

## Benchmarks

The existing harness measures the Rholang reducer.
These additions separate RSpace from the interpreter and cover the cases that the three workloads do not.

| ID | Type | Proposal | Answers |
| --- | --- | --- | --- |
| B1 | New | An RSpace benchmark with a trivial matcher and byte types, with no interpreter | The limit of RSpace alone, which is the limit for any machine |
| B2 | Extension | A join-heavy workload: each receive waits on `k` channels | The cost of wide phase B lock sets |
| B3 | Extension | A hot-channel workload: many senders and one persistent receiver | Contention on one stripe |
| B4 | Extension | Probes on phase A, phase B, the checkpoint mutex, and the hot store shards | Whether a channel lock or a record lock limits throughput |
| B5 | New | A stripe collision report: stripes held for each operation and the collision rate | Whether 4096 stripes is the correct count |
| B6 | New | A block-level sweep over the executor worker count and the conflict rate | The gain and the merge cost of parallel envelopes |
| B7 | Extension | A sweep that runs without `taskset`, with a note that the cores are not fixed | Local results on a development machine |
| B8 | New | The B1 workload with a matcher that runs in a WASM engine | The cost of the machine boundary for each COMM |

B1 and B4 come first.
They show whether the channel locks or the record locks are the limit, and the other items depend on that result.

Each benchmark records the revision, the core count, the workload, and the probe counts, as `scaling_report` does now.
A result supports a decision. It is not a verdict on a release.

## Phases

1. **Measure.** B1, B4, and B5 on both lines. Publish the lock share for each site.
2. **Remove measured contention.** The rows of O1 to O5 that phase 1 supports, each with an equivalence check on charges and traces.
3. **Define the machine port.** O8, with the Rholang interpreter as its first user and no behavior change.
4. **Prototype a second machine.** B8, then a WASM machine that meets the contract on a test network only.
5. **Schedule blocks.** B6, then O7 if the conflict rate supports it.

## Out of scope

- A change to consensus, to the merge rules, or to a charge.
- A build of RSpace or the node for a WASM host.
- A choice of WASM engine.
- A release date for any phase.

## Decisions

The maintainer must answer these before phase 3.

1. **D1 Data model.** One data model for all machines, or a model for each machine with a bridge.
2. **D2 Cost unit.** One cost unit for all machines, or a unit for each machine with a fixed rate.
3. **D3 Mixed COMM.** Whether a send from one machine can match a receive from another.
4. **D4 Glossary.** Whether to add *join closure* and *channel stripe* to the [Glossary](../Glossary.md).
5. **D5 Order in the event log.** Whether any consumer depends on the order between tasks. O1 depends on the answer.
