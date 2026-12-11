# Reified RSpaces: how to add a space kind

This document tells a Rust author how to add a [space kind](glossary.md#space-kind) to the node.
A space kind brings a new outer store, a new inner collection, or both, with their factories and system processes.
The document states the one storage rule that each kind obeys, and it derives why a kind changes no consensus code of the host.
It names each seam, which is a place where a kind gives its own behavior, and it gives a procedure that selects the seams.
It then builds two kinds from compiled test code, one chunk at a time.
It ends with the rules for a kind, the kind kit, the release procedure and the limits.

The [design](design.md) describes the shared layers, and the [specification](specification.md) states the behavior of the built-in families.
The [decision register](decision-register.md) is normative.
Where this document and the register differ, the register applies.

## Contents

- [Terms](#terms)
- [1. Purpose and reader](#1-purpose-and-reader)
- [2. Theory: the storage rule](#2-theory-the-storage-rule)
- [3. Architecture: the seams of a kind](#3-architecture-the-seams-of-a-kind)
- [4. Decision procedure: which seam a kind needs](#4-decision-procedure-which-seam-a-kind-needs)
- [5. Worked example 1: an order discipline](#5-worked-example-1-an-order-discipline)
- [6. Worked example 2: a query-selected kind](#6-worked-example-2-a-query-selected-kind)
- [7. Rules KR-1 to KR-9](#7-rules-kr-1-to-kr-9)
- [8. The kind kit](#8-the-kind-kit)
- [9. Release procedure](#9-release-procedure)
- [10. Limits](#10-limits)
- [References](#references)

## Terms

The [glossary](glossary.md) defines each linked term.
Table 1 defines the other terms of this document.

*Table 1. The terms of this document.*

| Term | Definition |
|---|---|
| Kind author | The person who writes the code of a [space kind](glossary.md#space-kind). They are the reader of this document. |
| Host | The RSpace of the node, in play or in replay. The glossary defines it in the entry [host operation](glossary.md#host-operation). |
| Validator | A node that takes part in consensus. The glossary defines it in the entry [play](glossary.md#play). |
| Consensus code | Code whose result enters a state root or an event log. Each validator must run the same consensus code, or the validators compute different states. |
| Op byte | The byte `op` of the id `[0xE0, op]` of an [op channel](glossary.md#op-channel). The byte selects a factory, a system process or an internal operation. |
| Shared layer | Code that serves every space kind and names no kind ([decision 126](decision-register.md#decision-126)). Table 10 lists the shared layers that call a kind. |
| Seam | A place where a space kind gives its own behavior: a trait item or a row of the registry. The register defines the term with the [kind seams plan](decision-register.md#terms-used-in-this-register). |
| Plan | The list of host operations that a space stages for one space operation, each with its [outcome](glossary.md#outcome). Section 2.3 defines the plan as a function. |
| Driver | Shared code that writes a plan from the answers of a discipline. The head driver, the [scan driver](glossary.md#scan-driver) and the [join engine](glossary.md#join-engine) are drivers. |
| Bind | One pattern with its channel in a [receive](glossary.md#receive). A [join](glossary.md#join) is a receive with more than one bind. |
| Window | The entries of a [collection](glossary.md#collection) that a bind of a join can bind, with their order. The enum `JoinWindow` names the five windows. |
| Side | One of the two parts of a collection: its records or its waiters. The enum `Side` names them. |
| Order discipline | A discipline that orders the entries of each side of a collection, so that only the head of a side interacts. The queue, the stack and the cell are order disciplines. |
| Pick | The order in which a plan tries candidates that no rule orders. Play shuffles the [canonical order](glossary.md#canonical-order), and replay finds the recorded pick ([decision 102](decision-register.md#decision-102)). |
| Element in flight | The datum of the send that runs now. Its transaction did not store it yet. |
| Selection order | The order in which a query gives its eligible records. The glossary entry [selection order](glossary.md#selection-order) also gives the rule of VectorDB, the built-in case. |
| Proof kind | The test kind `PlugRange` of `rholang/tests/reified_query_kind_plugin.rs`. It shows that a query-selected kind needs no edit of a shared file ([decision 138](decision-register.md#decision-138)). |
| Chunk | A numbered piece of a compiled test file that this document copies verbatim. The caption of a chunk cites its lines. |
| Pin | A line citation, a name or a policy value that a checker compares with the code ([decision 146](decision-register.md#decision-146)). |
| KR-1 to KR-9 | The rules for a space kind, in section 7. The kind seams plan [[KSPLAN](#ref-ksplan)] calls them K1 to K9, and a code comment writes "rule K2" for KR-2. |
| KF-n, KP-n, KM-n | A finding, a package and a need of a MeTTaTron space in the kind seams plan. The register entry [Labels of decisions 138 to 152](decision-register.md#terms-used-in-this-register) defines them. A code comment writes "finding F11" for KF-11. |

## 1. Purpose and reader

### 1.1 Purpose

This document is the one guide for the author of a space kind ([decision 140](decision-register.md#decision-140)).
Its goal is that a new kind needs no edit of a shared layer and no change of consensus code.
[Decision 126](decision-register.md#decision-126) sets the rule behind this goal.
Behavior that varies by kind goes behind a trait, and a shared layer names no kind.

The document lets a kind author do these tasks:

- Decide whether a native kind is the correct route for a new space (section 1.3).
- Explain why a kind changes no consensus code of the host (section 2).
- Select the seams that a kind needs (sections 3 and 4).
- Write a store, a discipline and a query window from two worked examples (sections 5 and 6).
- Check a kind against its rules with the kind kit (sections 7 and 8).
- Release a kind and update the pins (section 9).

### 1.2 Reader

The reader is a Rust author who never saw this code.
The reader knows traits, associated types, constants and statics of Rust.
The reader also knows a [send](glossary.md#send), a [receive](glossary.md#receive) and a [join](glossary.md#join) of [Rholang](glossary.md#rholang).
The user chapter [Reified Spaces](../../rholang/21-reified-spaces.md) shows how a program uses a space.

The document explains each seam in the same order.
It first gives the intuition, then the exact interface, then the shared code that calls the interface, and last the reason for its form.
Each fact about the code has a citation of the form `file.rs:N-M`, which names lines of the repository.

### 1.3 Four routes to a new space

A new space does not always need a new kind.
Table 2 lists the routes.
Select the first route that gives the behavior that the space needs.

*Table 2. The routes to a new space.*

| Route | What the author writes | Who must agree | Described in |
|---|---|---|---|
| A built-in family with params | A [factory](glossary.md#factory) call in Rholang | No one | [Specification, section 1.5](specification.md#15-families) |
| A built-in family with a [theory](glossary.md#theory) | A factory call that names a theory with `free Th()` | No one | [Theory seam](theory-seam.md) |
| A [user agent-backed space](glossary.md#user-agent-backed-space) | An agent in Rholang that keeps the obligations ASO-1 to ASO-3 | No one | [Agent API, section 12](agent-api.md#12-user-agent-backed-spaces) |
| A native kind | Rust code that the node links: this document | Each validator, in one coordinated release | This document |

The first three routes are program code.
An agent that breaks an obligation breaks the semantics of its own space, but it never breaks consensus ([Agent API, section 12.3](agent-api.md#123-the-obligations-of-the-agent)).
A native kind is consensus code, so it costs a release of the node (section 9).
Select a native kind only when a program cannot express the selection rule of the space, or cannot express it at an acceptable cost.

Two more routes of the FIPS [[FIPS-RRS](#ref-fips-rrs)] do not exist in the node.
The campaign reserves the op byte `0x20` for the factories of native engines, and no code uses it.
[Decision 17](decision-register.md#decision-17) postpones the registration of a space at run time ([matrix row RR-49](fips-conformance-matrix.md#rr-49)).

### 1.4 The size of a kind

Table 3 gives the size of each kind of work, with the code that shows it.
A count is a count of code lines without comment lines and blank lines.

*Table 3. The size of a kind.*

| Work | What the kind writes | Evidence |
|---|---|---|
| A keyed outer store | One constant, `NAME`. Each other item of `OuterStore` has a default. | The HashMap store, `rholang/src/rust/interpreter/spaces/outer/hashmap.rs:19-21` |
| An order discipline | Three constants, one associated type and three functions of `Discipline` | The queue, `rholang/src/rust/interpreter/spaces/disciplines/queue.rs:30-64` |
| A kind with a store, a discipline, three families and a recorded process | 95 lines | Worked example 1, `rholang/tests/reified_kind_plugin.rs:58-182` |
| A query-selected kind with two processes and a commit capture | 451 lines, of which 149 lines are the 12 steps of its query window | Worked example 2, `rholang/tests/reified_query_kind_plugin.rs:85-720` |

Neither example edits a file of a shared layer.
Each example registers its kind with one static in its own file.

## 2. Theory: the storage rule

### 2.1 The intuition

The node has one [RSpace](glossary.md#rspace), which this document calls the host.
The host is a [tuple space](glossary.md#tuple-space) [[Gel85](#ref-gel85)].
A send puts a [datum](glossary.md#datum) on a [channel](glossary.md#channel), and a receive waits for data that match its [patterns](glossary.md#pattern).
A send and a receive that match reduce in one [COMM event](glossary.md#comm-event), as the calculus of Rholang defines [[MR05](#ref-mr05)].

A [space](glossary.md#space) changes which record a receive meets.
A queue gives the oldest record, a stack gives the newest record, and a query gives the nearest record.
A space does not change how the node stores a record or how the node logs an event.
So the design divides the work between two parts.
The space plans: it decides which host operations occur.
The host executes: it applies the operations, writes the events and keeps the state.

A database has the same division.
A query planner selects the rows, and a storage engine reads and writes them.
A new rule of the planner needs no change of the storage engine.
In the same way, a new space kind needs no change of the host.

### 2.2 The rule

**Storage rule.** A space is not an implementor of the host interface `ISpace`.
A space plans host-equivalent produces and consumes on host channels of the one RSpace of the node.
A [space transaction](glossary.md#space-transaction) stages the plan, and the commit of the host applies it.
[Decision I-1](decision-register.md#i-1) and [decision 19](decision-register.md#decision-19) record the rule.
The [design](design.md#s1-purpose-and-the-rule-of-no-new-ispace-surface) describes the substrate that implements it.

The rule has three clauses.

- **State clause.** All state of a space is records on [storage channels](glossary.md#storage-channel) of the host: data, waiting continuations and join entries.
- **Plan clause.** A plan is a function of the [staged view](glossary.md#staged-view), the operation and the pick. A plan reads only channels that its transaction locked.
- **Commit clause.** Only the commit of the host changes state and writes events. The commit is shared code, and it has no parameter for a kind.

Table 4 gives the code that states each clause.

*Table 4. The storage rule in the code.*

| Clause | Code | What the code says |
|---|---|---|
| The rule | `rspace++/src/rspace/space_store_handle.rs:4-8` | A space agent stages whole host-equivalent operations, and "spaces are not `ISpace` implementors". |
| State | [Decision M-2](decision-register.md#m-2) and the glossary entry [space](glossary.md#space) | All spaces persist as ordinary channels inside the one RSpace of the node. |
| Plan | `rholang/src/rust/interpreter/spaces/generic.rs:88-90` | The plans read the staged view, and a plan reaches the transaction only through the context `Cx`. |
| Commit | `rspace++/src/rspace/space_store_handle.rs:1063-1067` | A staged produce or consume touches nothing of the host before the commit. |
| Commit | `rspace++/src/rspace/space_store_handle.rs:1130-1131` | The method `commit` is "the single mutation point". |

### 2.3 The model

Table 5 defines each symbol of this section.

*Table 5. The symbols of the model.*

| Symbol | Meaning |
|---|---|
| $`\Sigma`$ | The set of host states. A host state holds the data, the waiting continuations and the join entries of each channel. |
| $`\sigma`$ | One host state, as the staged view of a transaction shows it. |
| $`O`$ | The set of space operations: a produce, a consume, a settle or a join (the enum `SpaceOp`). |
| $`o`$ | One space operation. |
| $`\Pi`$ | The set of picks. A pick gives the order of the candidates of each search of a plan. |
| $`\pi`$ | One pick. |
| $`H`$ | The set of host operations with an outcome: a produce with Store or Fire, or a consume with Park or Fire. |
| $`H^{*}`$ | The set of finite lists of host operations. |
| $`E`$ | The set of space errors (the enum `SpaceError`). |
| $`L^{*}`$ | The set of finite lists of [event log](glossary.md#event-log) rows: Produce, Consume and COMM events. |
| $`\kappa`$ | One space kind. |
| $`A \uplus B`$ | The disjoint union of the sets $`A`$ and $`B`$. |
| $`\mathrm{root}(\sigma)`$ | The state root of the state $`\sigma`$: the root hash of the [history trie](glossary.md#history-trie) that holds $`\sigma`$. |

The plan of a kind $`\kappa`$ is a function.
It maps a state, an operation and a pick to a list of host operations, or to an error:

```math
\mathrm{plan}_{\kappa} : \Sigma \times O \times \Pi \to H^{*} \uplus E
```

The commit is a function of the host.
It maps a state and a list of host operations to the next state and to the event log rows of the list:

```math
\mathrm{commit} : \Sigma \times H^{*} \to \Sigma \times L^{*}
```

The commit has no index $`\kappa`$, because it is the same code for each kind.
One space transaction is the composition of the two functions:

```math
\mathrm{step}_{\kappa}(\sigma, o, \pi) = \mathrm{commit}\bigl(\sigma, \mathrm{plan}_{\kappa}(\sigma, o, \pi)\bigr)
\qquad \text{when } \mathrm{plan}_{\kappa}(\sigma, o, \pi) \in H^{*}
```

When the plan is an error, the transaction commits the operations that it staged before the error, and the job then raises the error.
A transaction that staged nothing commits its first operation as a stored operation with no COMM.
This rule holds for each error after the readiness check of the job, `CHECK-READY`, which section 3.2 describes ([decision 158](decision-register.md#decision-158)).
A check that reads only the config and the input runs before `CHECK-READY`, so its failure commits nothing.
In each case the deploy fails, and the rollback of `ca-canary` removes the rows of the failed job.

*Changed by the base change to `ca-canary` ([decision 158](decision-register.md#decision-158)): a plan that fails after `CHECK-READY` commits the operations that it staged. Before, the transaction applied none of the operations that it staged, and [decision 92](decision-register.md#decision-92) described the anchor that such a transaction could still commit.*

The three clauses of the rule are three statements about the model.
The state clause says that the state of each space is a part of $`\sigma`$.
The plan clause says that $`\mathrm{plan}_{\kappa}`$ is a function: equal arguments give equal plans.
The commit clause says that $`\sigma`$ changes only through $`\mathrm{commit}`$.

### 2.4 Why a kind changes no consensus code

The host has four consensus tasks: the checkpoint with its state root, replay, merge and the cost of a [deploy](glossary.md#deploy).
Each task reads only what the commit writes, which is the state $`\sigma`$ and the rows of $`L^{*}`$.
The commit is the same code for each kind.
So each task works for a new kind with no new code.
A kind owes each task one property of its plan, and Table 6 lists these properties.

*Table 6. The consensus tasks of the host and what a kind owes.*

| Task of the host | What the task reads | What the kind owes | Rule |
|---|---|---|---|
| Checkpoint and state root | The state $`\sigma`$ | No state outside $`\sigma`$ | KR-1 |
| Replay | The recorded rows, and the plan that replay computes again | A plan that is a function of $`\sigma`$, $`o`$ and $`\pi`$ | KR-2, KR-3, KR-5 |
| Merge | The event logs of two branches | The constant `USES_COUNTER` | KR-9 |
| Cost | The charges of each committed row as a host operation | A bound of the work of one transaction | KR-4 |

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the cost task reads the charges that each row makes as a host operation. Before, it read the observer calls of each committed row.*

The next four sections derive the rows of the table.

#### 2.4.1 Checkpoint and state root

A hard [checkpoint](glossary.md#checkpoint) writes the [hot store](glossary.md#hot-store) into the history trie and returns $`\mathrm{root}(\sigma)`$.
By the state clause, the state of each space is a part of $`\sigma`$.
So the checkpoint of the host saves each space, and $`\mathrm{root}(\sigma)`$ covers each space.
A kind writes no code for a checkpoint, a reset or a restart.

The converse shows why rule KR-1 exists.
Assume that a kind keeps a value $`x`$ outside $`\sigma`$, for example in an atomic of its discipline or in a file.
A reset to an earlier root restores $`\sigma`$, and it does not restore $`x`$.
A second validator has the same $`\sigma`$ and another $`x`$.
A plan that reads $`x`$ is then no function of $`\sigma`$, and two validators can stage different plans.

The traits help to keep this rule.
Each function of `Discipline` takes `&self` or no receiver, and the agent of a family is a `static` value.
So a discipline has no place for a mutable field, unless its author adds interior mutability on purpose.

#### 2.4.2 Replay

[Replay](glossary.md#replay) executes the deploys of a [block](glossary.md#block) again, and it must reach the same state root.
For a space transaction, replay computes the plan again and stages it.
In [rigged replay](glossary.md#rigged-replay), each staged operation follows its recorded row in the [rigged log](glossary.md#rigged-log), and the commit uses each row once (`rspace++/src/rspace/space_store_handle.rs:103-105`).
An event that differs from its recorded row fails the commit with `RowDivergence` or `ReplayDivergence` (`rspace++/src/rspace/space_store_handle.rs:206-212`).
A record that ends before the last operation of its job leaves a cut [ticket](glossary.md#ticket) (`rspace++/src/rspace/space_store_handle.rs:243-247`).
The check `check_replay_data` reports each such ticket as `UnusedCommEvent`, and Casper accepts that error only for a failed deploy ([decision 156](decision-register.md#decision-156)).

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): replay checks each staged operation against the rigged log. Before, in native replay, each staged operation met its recorded journal row at the commit. A missing or unfit row failed the commit closed ([decision 92](decision-register.md#decision-92)).*

Two results follow.

**Soundness needs no code of a kind.**
The comparison of a staged operation with its recorded row is code of the host.
So a wrong plan cannot pass replay.
It can only make the block fail.

**Completeness needs the plan clause.**
A valid block passes replay only when replay stages the plan of play.
Replay has three inputs for a plan.
The first input is the state $`\sigma`$, which replay built from the same blocks.
The second input is the operation $`o`$, which comes from the same deploy.
The third input is the pick $`\pi`$, which replay reads from the recorded rows.

The pick helpers of the staged view give the pick in both modes (`rholang/src/rust/interpreter/spaces/generic.rs:1375-1420`).
In play, a helper shuffles the canonical order of the candidates one time.
In rigged replay, a helper puts first each candidate that a recorded COMM of the operation names.
So a plan must take each random choice from a pick helper, and it must read nothing else.
A plan that reads a fourth input has no such source in replay, and a valid block can then fail.
This is rule KR-2.

These values are fourth inputs in Rust code:

- The iteration order of a `HashMap` or a `HashSet`. The traits use `BTreeMap` for each map of params.
- The system clock, and a random generator of the process.
- The address of an allocation, and the interleaving of threads.
- A static value that an earlier operation changed.
- The answer of an external service.

The answer of a service is the one fourth input that a kind can need.
A service answers through a [recorded process](glossary.md#recorded-process).
Play records the reply on the produce event of the reply, and replay delivers the record and asks no service.
The reply is then a part of the recorded rows, so replay has it.
This is rule KR-5.

The [specification](specification.md#11-determinism) states the determinism rules of the built-in families in full.
The kit check `check_play_replay` tests the result for each family of a kind (section 8).

#### 2.4.3 Merge

A [merge](glossary.md#merge) combines the state changes of blocks from concurrent branches.
The merger reads the event logs of the branches, and it reads only the channels that a log names.
The rows of a space transaction are ordinary Produce, Consume and COMM events, because the commit of the host writes them.
So the three conflict checks of the host apply to each space, with no code of a kind.
[Event coverage](glossary.md#event-coverage) holds for the same reason: each change of a space is a committed host operation, so the log names its channel.

One question remains that only the kind can answer.
Does the result of two operations on one collection depend on their order?
The constant `Discipline::USES_COUNTER` gives the answer.

With `USES_COUNTER = true`, each operation on a collection consumes the record of its [collection counter](glossary.md#collection-counter).
The operation then produces the record again with the next value.
Let $`v`$ be the value of the counter before an operation.
A fresh operation takes $`v`$ as the order of its element:

```math
\mathit{ord} = v, \qquad v' = v + 1
```

Here $`\mathit{ord}`$ is the order of the element, and $`v'`$ is the value of the counter after the operation.
The first operation on a collection finds no counter record.
It consumes the [space counter](glossary.md#space-counter) of its space, takes the order 0, and opens the collection counter with the value 1.
So the orders of a collection ascend in commit order.
A [re-issued](glossary.md#re-issue) [persistent](glossary.md#persistent) operation keeps the order of its first round ([decision 43](decision-register.md#decision-43)).

Now assume two branches that start from one state with the counter value $`v`$.
One produce event wrote the record with the value $`v`$.
The first operation of each branch on the collection consumes this one record.
Merge check #1 is a race: both branches destroy the same non-persistent produce or consume in a COMM event.
So the merger finds the conflict, and the operations on one ordered collection stay serializable ([decision 31](decision-register.md#decision-31), [decision M-1](decision-register.md#m-1)).
Two branches that each open a collection of one space race on the space counter in the same way.

With `USES_COUNTER = false`, no operation bumps a counter, and each order is 0.
Two branches that each write one collection then merge.
The kind states with this value that two such writes commute: each serial order of the two writes gives the same state.
The three checks of the host still find each other conflict, for example two receives that take one record.
The bag, the set and the VectorDB make this statement.
This is rule KR-9.

#### 2.4.4 Cost

A space operation meters exactly as the host operations of its rows meter on `ca-canary` ([decision 157](decision-register.md#decision-157)).
Each produce or consume row of a space transaction is one host operation.
A COMM row is the result of the row that triggered it.
The interpreter charges the issue and the result of each row through the trait `SpaceOpCharges` (`rspace++/src/rspace/space_store_handle.rs:29-32`).
Its implementation calls the functions with which `ChargingRSpace` and `RSpace` charge a host operation, in their order (`rholang/src/rust/interpreter/reified/charges.rs:1-16`):

1. The nesting check of the stored terms and the issue charge, before the row logs its event.
2. The log of the event.
3. The search charge, which the play host makes after the log, as `RSpace` does (`rspace++/src/rspace/rspace/space_play.rs:3-19`).
4. The result charge of `handle_result`, or of `left_in_space_match` under the rule `LeftInSpace`.

The class of a row selects the host form of its charge (`rholang/src/rust/interpreter/reified/charges.rs:62-83`).
A row that issues a stored record again charges as the host re-issue or re-store of that record, under `membrane::settling`.
The staging functions of `Cx` give each row its class, from the issuer of its record (`rholang/src/rust/interpreter/spaces/generic.rs:1152-1161`).
In play under the v6 meter, the job holds the needs of all COMMs of a transaction in one hold, all or nothing (`rholang/src/rust/interpreter/reified/charges.rs:256-261`).
A refused hold applies rule R7 of [decision 156](decision-register.md#decision-156): the plan excludes the last fire of the program and stages again (section 3.2).

The charges are code of the host, so equal rows give equal costs in play and in replay, with no code of a kind.
No item of `OuterStore`, `Discipline` or `QueryWindow` returns a cost.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): each row charges its issue, its search and its result as a host operation of `ca-canary`. Before, a space operation metered only its COMMs and its stored bytes, through the calls of the [accounting observer](glossary.md#accounting-observer) of the host.*

The search charge of a row prices the search of its host operation, and no charge prices the other steps of a plan.
So each plan must bound its work.
The shared drivers give the bound: one transaction makes at most `FIRE_ROUND_CAP` fires, which is 64, and then the operation re-issues ([decision 49](decision-register.md#decision-49), [decision I-21](decision-register.md#i-21)).
A kind that searches the records of a collection must also bound the number of the records.
This is rule KR-4.

#### 2.4.5 What remains: a kind is consensus code

The four results say that a kind adds no code to the host.
They do not say that a kind is outside consensus.
The function $`\mathrm{plan}_{\kappa}`$ decides which COMM events fire, so its result enters $`\mathrm{root}(\sigma)`$.
Two validators with different code for $`\mathrm{plan}_{\kappa}`$ compute different roots.
This is the state machine rule of replicated services: each replica must run the same deterministic transitions [[Sch90](#ref-sch90)].

Three rules follow.
Each validator must link the same kinds (KR-7).
Each name and each op byte that a stored record or a program holds must stay stable (KR-8).
A kind must add no protobuf field, because a new field changes the encoding of `Par`, which is consensus code (KR-6).

*Changed by the base change to `ca-canary` ([decision 155](decision-register.md#decision-155)): a field with a presence flag keeps the bytes of the terms without it. Before, this sentence said that a new field changes the bytes of each `Par` and so each state root.*

Table 7 lists each place where consensus meets a space, and what a kind gives there.

*Table 7. The places where consensus meets a space.*

| Place | What the host does | What a kind gives |
|---|---|---|
| Event log rows | The commit writes base Produce, Consume and COMM events. | Nothing |
| Rigged replay | Each staged row follows its recorded row in the rigged log, and the commit uses each row once. | Nothing |
| Replay order | Replay commits each transaction in the order of the rigged log on its lock keys (rules R0 to R7). | `Discipline::declared`, or nothing |
| Merge and conflicts | The merger reads the event logs. | `Discipline::USES_COUNTER` |
| State root | The records of a space are host data. | Nothing |
| Cost | The commit charges each row as a host operation. | Nothing |
| Recorded processes | The dispatch records the reply in play and delivers it in replay. | The form of the handler: `KindHandler::Recorded` |
| Node start | The node calls `check_space_kinds` and `install_space_services`. | One `SPACE_KINDS` static |

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the rows "Rigged replay" and "Replay order" describe rigged replay and its rules R0 to R7. Before, the row "Native replay" said that each staged row met its recorded row at the commit. The row "Replay order" said that each row named the [space counter](glossary.md#space-counter) of its space in its footprint ([decision 92](decision-register.md#decision-92)).*

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the commit charges each row as a host operation. Before, the row "Cost" said that the commit made the observer calls of each row.*

The crates `casper` and `node` hold no code for one kind.
The node calls only the two functions of the last row (`node/src/rust/runtime/setup.rs:339-341` and line 1020 of the same file).

### 2.5 The form of the FIPS and the form of the code

The FIPS describes a space as layers of objects [[FIPS-RRS](#ref-fips-rrs)].
The code keeps the layers and changes their form, because of the storage rule.
In the FIPS, a collection is an object that holds data.
In the code, a collection is a strategy that holds no data: it plans operations on the records of the host.
Table 8 compares the two forms.

*Table 8. The layers of the FIPS and the code.*

| Layers of the FIPS | Form of the FIPS | Form of the code | Matrix row |
|---|---|---|---|
| 1 and 2 | The traits `DataCollection`, `ContinuationCollection` and `ChannelStore` | The traits `Discipline` and `OuterStore`, which plan whole operations on the staged view | [RR-45](fips-conformance-matrix.md#rr-45) |
| 3 and 4 | The trait `SpaceAgent`, with extension traits for checkpoints and replay | The host does both tasks for each space, so a kind gets both with no code | [RR-46](fips-conformance-matrix.md#rr-46) |
| 5 | A generic RSpace over a store and a [matcher](glossary.md#matcher) | `GenericSpace<S, D>` with the injected matcher of the host | [RR-47](fips-conformance-matrix.md#rr-47) |
| 6 | A registry that registers factories at run time | The slice `SPACE_KINDS`, which the linker fills | [RR-49](fips-conformance-matrix.md#rr-49) |

The matcher is not a parameter of a kind.
The host matcher binds each pattern, so the row check of replay stays with the host (section 10).

## 3. Architecture: the seams of a kind

### 3.1 The parts and the calls

A [space family](glossary.md#space-family) is a pair of an [outer store](glossary.md#outer-store) and an [inner collection](glossary.md#inner-collection).
The type `GenericSpace<S, D>` composes the pair.
The type `S` implements the trait `OuterStore`, and the type `D` implements the trait `Discipline`.
A kind gives one of the two types, or both.
Each other part of a space is a shared layer.

Each seam hides one decision that varies between kinds.
A shared layer then depends on the interface of the seam and not on the decision.
This is the criterion of information hiding for the division of a system into modules [[Par72](#ref-par72)].
[Decision 134](decision-register.md#decision-134) adds one condition.
A new trait comes only when no existing trait can carry the variation.

Figure 1 shows the seams of a kind and the shared layers that call them.

![Component diagram. A package at the left holds the code of a kind author. Its parts are the outer store, the discipline with its head functions and its window steps, and the query window. Its other parts are the commit capture with its commit effect, the constructor rules with the config entries, and the kind handlers. The package also holds the one registry static and the rows of the kind kit. A package in the middle holds the shared layers. They are the factory constructor, the registry with its check, the family agent, and the generic space with its two drivers. The join engine, the dispatch of system processes, and the runtime with the handle are shared layers too. Arrows go from each shared layer to the seam that it calls. The generic space and the join engine stage host operations in the space transaction of the substrate. The commit of the substrate applies them to the host at the right. The host owns the event log, rigged replay, merge, the checkpoint with the state root, and the charges of each row as a host operation. The node start checks the registry and installs the services of each kind. The kind kit runs test programs against each registered family. No arrow goes from the host to the code of a kind.](diagrams/58-kind-seams-components.svg)

*Figure 1. Source: [diagrams/58-kind-seams-components.puml](diagrams/58-kind-seams-components.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

Table 9 lists the seams, and Table 10 lists the shared layers that call them.

*Table 9. The seams of a kind.*

| Seam | Form | Section |
|---|---|---|
| Outer store | The trait `OuterStore` | 3.3 |
| Inner collection | The trait `Discipline` | 3.4 |
| Join window | The constant `Discipline::JOIN_WINDOW` and the steps of the selected window | 3.5 |
| [Query window](glossary.md#query-window) | The trait `QueryWindow`, the type `Discipline::Window` and the placeholder `NoQueryWindow` | 3.5 |
| [Engine route](glossary.md#engine-route) | The constant `Discipline::ENGINE_ROUTE` | 3.5 |
| Data of a list | The shared functions `list_data`, `payload_value` and `list_of` | 3.5 |
| [Commit capture](glossary.md#commit-capture) | The traits `CommitCapture` and `CommitEffect`, and the function `Discipline::commit_capture` | 3.6 |
| Registry | The struct `SpaceKind`, the slice `SPACE_KINDS`, the functions `Family::new`, `Family::channel` and `Family::aliased`, and the check `check_space_kinds` | 3.7 |
| [Kind handler](glossary.md#kind-handler) | The struct `SpaceProcess`, the variants `KindHandler::Plain` and `KindHandler::Recorded`, and the enum `ServiceFailure` | 3.8 |
| [Param rule](glossary.md#param-rule) | The functions `OuterStore::param_rule` and `Discipline::param_rule` | 3.9 |
| [Creation rule](glossary.md#creation-rule) | The function `Discipline::check_creation` | 3.9 |
| Config entries | The function `Discipline::config_entries` | 3.9 |
| [Kind prelude](glossary.md#kind-prelude) | The module `rholang/src/rust/interpreter/spaces/kind.rs` | 3.10 |
| [Kind kit](glossary.md#kind-kit) | The test module `rholang/tests/support/kind_kit.rs` | 8 |

*Table 10. The shared layers that call a kind.*

| Shared layer | Code | What it calls |
|---|---|---|
| Factory constructor | `FactoryConstructor::validate`, `rholang/src/rust/interpreter/spaces/factory/constructor.rs:74-124` | The qualifiers of the store, the param rules and the creation rule |
| Registry | `rholang/src/rust/interpreter/spaces/families.rs:641-678` | The rows of each `SpaceKind` |
| Family agent | `dispatch`, `rholang/src/rust/interpreter/spaces/families.rs:818-827` | The agent of the family that the [config record](glossary.md#config-record) names |
| Generic space | `rholang/src/rust/interpreter/spaces/generic.rs` | `OuterStore`, `Discipline` and the commit capture |
| Join engine | `rholang/src/rust/interpreter/spaces/join.rs` | The steps of the window of the discipline |
| Dispatch of system processes | `rholang/src/rust/interpreter/reified/system_processes.rs:848-901` | The handler of a kind process |
| Runtime | `ReifiedRuntime::run_op`, `rholang/src/rust/interpreter/reified/runtime.rs:247-266` | The [commit effect](glossary.md#commit-effect) |
| [Handle](glossary.md#handle) | `config_reply` of `rholang/src/rust/interpreter/reified/handle.rs` | The config entries |
| Node start | `node/src/rust/runtime/setup.rs:339-341` | `check_space_kinds`, and later `install_space_services` |

### 3.2 The path of one operation

This section shows where the shared code calls each seam during one space operation.
The pseudocode uses the notation of the [design, section S5](design.md#s5-algorithms).
An outline names its steps in angle brackets, and the text then defines each step, in the literate form of Knuth [[Knu84](#ref-knu84)].

The function `prepare_collection_op` and the functions that it calls implement the outline (`rholang/src/rust/interpreter/spaces/generic.rs:3042-3067`).
In the outline, `S` is the outer store of the family and `D` is its discipline.
`C(sid)` is the config channel of the space, and `S(sid)` is its [space counter](glossary.md#space-counter).
`S(sid,k)` and `D(sid,k)` are the counter channel and the data channel of the collection `k`.

```text
RUN-OPERATION(op):                                        ▷ one space transaction
    txn ← begin phase A over [C(sid), S(sid), S(sid,k), D(sid,k)]
    config ← the config record on C(sid)                  ▷ DanglingName, DanglingHandle
    family ← the registered family that config names      ▷ FamilyUnavailable
    ⟨Declare and charge the first row⟩
    route ← ⟨Classify the operation⟩
    lock phase B over the own keys and the keys of the scope of route
    ⟨Check the operation before any staging⟩
    ⟨Check that the job is ready⟩
    staging ← ⟨Plan and stage the operation⟩
    ⟨End the staging⟩
    receipt ← commit(txn)                                 ▷ the host, exactly one time
    if staging is an error: raise it                      ▷ rule R6
    ⟨Derive and publish the commit effect⟩
    return the fired continuations and the re-issue
```

The first three lines are shared code that calls no seam.
Phase A locks the channels of the [routed layout](#33-the-outer-store) before the config names the family.
Each job of a space locks `C(sid)`, so the jobs of one space run one after the other ([decision 94](decision-register.md#decision-94)).

⟨Declare and charge the first row⟩.
A transaction stages its [anchor](glossary.md#anchor) first, unless its plan declares its own first operation (rule R0 of [decision 156](decision-register.md#decision-156)).
The anchor is a consume of the config record, and it changes no state of the space.
The discipline gives the declaration with `Discipline::declared`, and the default declares nothing.
The job then charges the issue of its first row before it reads the state (`rholang/src/rust/interpreter/spaces/generic.rs:3037-3055`).
So play and [rigged replay](glossary.md#rigged-replay) make this charge at the same point.

```text
    declared ← D.declared(config, D(sid,k), op)           ▷ default: None
    if declared ≠ None: txn records the source of declared
    charge the issue of the first row: declared, or else the anchor
```

⟨Classify the operation⟩.
The store decides the route, and the default of `OuterStore::classify` is the keyed classification (`rholang/src/rust/interpreter/spaces/join.rs:323-346`).
A `Single` operation runs in the driver of its discipline.
A `Join` operation runs in the join engine over its [join scope](glossary.md#join-scope).
The constant `ENGINE_ROUTE` sends each operation of a discipline to the join engine.

```text
    if D::ENGINE_ROUTE, or op is a join, or op is a settle with a cascade:
        route ← Join(the scope of op)
    else if the data channel of op holds a join group of other channels:
        route ← Join(the scope of op)
    else:
        route ← Single
```

⟨Check the operation before any staging⟩.
Each route makes the same checks, and a refused operation stages nothing and bumps no counter.
The store checks the key, the payload and the patterns.
The shared code then checks each named key against the schema of the discipline.
The discipline checks the values, and then the datum of a send.
A space with a theory also admits the values of a send in this step.

```text
    S.check_key(config, channel, key)                     ▷ for example NotAnIndexName
    S.check_payload(data) for a send                      ▷ for example PayloadNotEmpty
    S.check_patterns(pattern) for each bind               ▷ for example PatternNotEmpty
    require each send key ∈ D::SEND_PARAMS                ▷ UnknownParam
    require each query key ∈ D::QUERY_PARAMS              ▷ UnknownParam, QuerySpecUnsupported
    D.check_values(config, params, query)                 ▷ the error of the kind
    D.check_datum(config, params, data) for a send        ▷ the error of the kind
```

Each of these checks reads only the config and the input, and each runs before `CHECK-READY`.
So a failed check commits nothing, and rigged replay needs no record of it ([decision 158](decision-register.md#decision-158)).

⟨Check that the job is ready⟩.
This step is `CHECK-READY`, and it does nothing in play (`rspace++/src/rspace/space_store_handle.rs:1092-1099`).
In rigged replay, it locates the first row of the job in the [rigged log](glossary.md#rigged-log).
That row is the earliest unused log position of its anchor or of its declared operation.
The job is ready when each earlier log position on each channel of its [lock-key set](glossary.md#lock-key-set) is used.
Otherwise the step fails with `NotReady` before any staging, and the runtime parks the job as a [ticket](glossary.md#ticket).

⟨Plan and stage the operation⟩.
On the `Single` route, the shared code bumps the counter and then calls the plan of the discipline.
The default plans are the head driver, which section 5.3 explains.
On the `Join` route, the join engine bumps the counter of each own collection one time.
It then searches the window of each collection of the scope, and it stages the fires, the stores and the parks.

```text
    if route is Single:
        ord ← the counter value before the bump, or 0 without D::USES_COUNTER
        match op:
            Produce → D.offer(cx, op, ord)                ▷ default: the head driver
            Consume → D.receive(cx, op, ord)              ▷ default: the head driver
            Settle  → D.settle_job(cx, op)                ▷ default: fails
    if route is Join(scope):
        run the join engine with the window D::JOIN_WINDOW
```

In rigged replay, each staged operation takes the next row of the rigged log on the lock keys of the transaction (`rspace++/src/rspace/space_store_handle.rs:34-37`).

⟨End the staging⟩.
This step is shared code, and it calls no seam (`rholang/src/rust/interpreter/spaces/generic.rs:3381-3443`).
The transaction commits at least one row.
After a staging error with nothing staged, the transaction stores its first row, so the job leaves a row in the log (rule R6).

In play under the v6 meter, the job holds the needs of the staged COMMs, all or nothing.
A refused hold excludes the last fire of the program, and the plan stages again (rule R7).
When no fire of the program is left, the transaction stores its anchor alone.

A staging error after `CHECK-READY` keeps the operations that the staging staged, and the job raises the error after the commit ([decision 158](decision-register.md#decision-158)).
So a check that can fail after a plan staged a row also commits that row, for example the bump of the counter.
A kind puts each check that reads only the config and the input into `check_values`, `check_datum` or `OuterStore::check_allocation`.
In rigged replay, a record that ends during the staging keeps the staged prefix, and the commit decides the end of the record (rule R3).

```text
    loop:
        if nothing is staged: stage the first row as stored after an error, or else the anchor
        if there is no v6 meter of play, or the hold of the staged COMMs passes: stop
        if a fire of the program is staged: exclude the last one, and stage again   ▷ rule R7
        else: discard the staging, stage the anchor as stored, and stop             ▷ rule R7
```

⟨Derive and publish the commit effect⟩.
A kind without a commit capture skips this step.
Section 3.6 gives the contract of the capture.

```text
    capture ← D::commit_capture(config)                   ▷ default: None
    for each store that the plan stages: capture.store(index, channel, record, persistent)
    after the commit: effect ← capture.effect(receipt)
    in play: effect.publish()                             ▷ before the lock stripes are free
    in rigged replay and in reporting: publish nothing
```

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the path gained three steps: the first row, `CHECK-READY` and the end of the staging. Before, the path had none of these steps, and native replay published no effect.*

### 3.3 The outer store

**Intuition.** The outer store answers three questions about a channel.
Which collection does the channel name?
Where do the records and the counter of that collection live?
Which keys, payloads and patterns does the store accept?

**Interface.** The trait is `OuterStore` (`rholang/src/rust/interpreter/spaces/generic.rs:334-479`).
Only the constant `NAME` has no default.
Table 11 lists each item.

*Table 11. The items of the trait `OuterStore`.*

| Item | Default | What the store decides |
|---|---|---|
| `const NAME: &'static str` | Required | The `outer` name of the family in the config record and in the factory [URN](glossary.md#urn) |
| `const QUALIFIERS` | Each [qualifier](glossary.md#qualifier) | The qualifiers that a space of the store can have |
| `const ALLOCATOR: bool` | `false` | True when the store allocates index names |
| `fn param_rule(key)` | `None` | The param rule of a constructor param that the store brings |
| `fn key(&self, channel)` | `CollectionKey::of_channel` | The [collection key](glossary.md#collection-key) of the collection that a channel names |
| `fn check_key(&self, config, channel, key)` | Accepts each key | A check of the routed key before any staging |
| `fn check_payload(&self, data)` | Accepts each payload | A check of the payload of a send before any staging |
| `fn check_patterns(&self, pattern)` | Accepts each pattern | A check of the pattern of a receive bind before any staging |
| `fn data_channel(&self, space, key)` | The data channel of the routed layout | The channel of the records and the waiting continuations of a collection |
| `fn counter_channel(&self, space, key)` | The counter channel of the routed layout | The counter channel of a collection |
| `fn creation_records(&self, space, random, seal)` | No record | The records that the creation of a space stages after the space counter. Each record carries the [seal](glossary.md#seal) of the factory call. |
| `fn check_allocation(&self, config)` | Accepts each config | A check of the config before an allocation, before `CHECK-READY` |
| `fn allocate(&self, cx, config, op)` | Fails | The allocation of index names, only for a store with `ALLOCATOR` |
| `fn gensym(&self, space, random)` | A name with a random tail | A fresh name of the space for the handle method `gensym` |
| `fn classify(agent, opened, op)` | `join::classify` | The route of an operation |
| `fn run_join(agent, env, opened, scope, op)` | `join::run_join` | The run of the join engine with the join source of the store |
| `fn first_row(agent, opened, op)` | `Discipline::declared` on the data channel | The own first operation that an operation declares (rule R0), or `None` |

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): `creation_records` takes the seal of the factory call. Before, it took the cost authority of the call.*

**How the shared code calls it.**
The registry reads `NAME` and `QUALIFIERS` when `Family::new` builds a family.
The factory constructor reads the qualifiers and the param rule.
The generic space and the join engine call the checks before any staging, and they call the layout functions for each channel that they touch.

An allocation job charges the issue of its anchor and then calls `check_allocation`, before `CHECK-READY` (`rholang/src/rust/interpreter/spaces/generic.rs:3891-3921`).
So a failed check of the config commits nothing, and rigged replay needs no record of it ([decision 158](decision-register.md#decision-158)).
The Array store checks the shape of the config there (`rholang/src/rust/interpreter/spaces/outer/array.rs:170-174`).
A store with a join source of its own declares no first row in `first_row`, so its transactions stage their anchor first.

**The routed layout.**
The defaults of `key`, `data_channel` and `counter_channel` are the routed layout.
Phase A of each keyed operation locks the channels of this layout before the config names the family (`rholang/src/rust/interpreter/spaces/families.rs:799-809`).
So a new store keeps these three defaults, or it delegates them to the HashMap store, as the Array store does (`rholang/src/rust/interpreter/spaces/outer/array.rs:118-198`).
A store with a layout of its own needs a join source of its own, and that trait is not open (section 10).

**Why this form.**
A keyed store differs from the HashMap store only in what it accepts and in what it creates.
So each of these differences is one function with a default that accepts.
The HashSet store is an example: it restricts the payload and the pattern to the [unit](glossary.md#unit), and it takes only the `seq` qualifier (`rholang/src/rust/interpreter/spaces/outer/hashset.rs:38-78`).

### 3.4 The inner collection

**Intuition.** The inner collection answers one question: which entries interact, and in which order?
A collection has two sides.
The side `Side::Data` holds the records, and the side `Side::Waiters` holds the waiting continuations.
The code calls an inner collection a discipline.
A discipline holds no data, because the records of both sides are records of the host.

**Interface.** The trait is `Discipline` (`rholang/src/rust/interpreter/spaces/generic.rs:560-793`).
It has 9 constants and 1 associated type, and 4 of these items have no default.
It has 20 functions, and 3 of them have no default body.
Table 12 and Table 13 list them.

*Table 12. The constants and the type of the trait `Discipline`.*

| Item | Default | Meaning |
|---|---|---|
| `const NAME: &'static str` | Required | The `inner` name of the family in the config record and in the factory URN |
| `const USES_COUNTER: bool` | Required | True when each operation bumps the collection counter. The value states the merge rule (KR-9). |
| `const SEND_PARAMS` | Required | The named params that a send takes |
| `type Window: QueryWindow` | Required | The steps of the query window, or `NoQueryWindow` |
| `const QUERY_PARAMS` | `&[]` | The named params that the query of a receive takes. Without them, each query fails with `QuerySpecUnsupported`. |
| `const CAPACITY: Option<usize>` | `None` | The most entries of each side of a collection |
| `const JOIN_WINDOW: JoinWindow` | `JoinWindow::Head` | The window of a join bind (Table 14) |
| `const ENGINE_ROUTE: bool` | `false` | True when the join engine runs each operation of the discipline |
| `const RANDOM_PICKS: bool` | `false` | True when a plan of the discipline can pick at random in play |
| `const SETTLES: bool` | `false` | True when the discipline [settles](glossary.md#settle) after its plan |

*Table 13. The functions of the trait `Discipline`.*

| Function | Default | Meaning |
|---|---|---|
| `head(&self, side, entries)` | Required | The index of the entry that interacts next on a side, or `None` for an empty side |
| `reaches_head(&self, side, queued)` | Required | True when a fresh element becomes the head of a side that holds `queued` entries |
| `precedes(&self, side, ord, head)` | Required | True when an element with the order `ord` interacts before a head with the order `head` |
| `param_rule(key)` | `None` | The param rule of a constructor param. It comes before the rule of the store. |
| `bound(&self, config, side)` | `CAPACITY` on both sides | The bound of one side of a collection, with the error of its excess |
| `check_values(&self, config, params, query)` | Accepts each value | A check of the values of the send params and of the query, before the bump |
| `check_datum(&self, config, params, data)` | Accepts each datum | A check of the datum of a send, before the bump and before `CHECK-READY` |
| `offer(&self, cx, op, ord)` | The head driver | The plan of a produce |
| `receive(&self, cx, op, ord)` | The head driver | The plan of a consume |
| `restore(&self, cx, record)` | A plain store | The [re-store](glossary.md#re-store) of a record that a [peek](glossary.md#peek) fire removed |
| `declared(&self, config, data, op)` | `None` | The own first operation that the plan of an operation stages first, in place of an anchor (rule R0) |
| `settle_before(&self, cx, op)` | Owes no fire | The fires that the discipline owes before a plan |
| `settle_after(&self, cx, op)` | Owes no fire | The fires that the discipline owes after a plan |
| `settle_job(&self, cx, op)` | Fails | The plan of a re-issued settle |
| `join_class_key(&self, payload)` | `None` | The class of a payload in a join window |
| `send_level(params)` | Fails closed | The [level](glossary.md#level) of a send, for the lanes window |
| `receive_lane(query)` | Fails closed | The [lane](glossary.md#lane) of a receive, for the lanes window |
| `commit_capture(config)` | `None` | The commit capture of a plan over a space |
| `check_creation(qualifier, params)` | Accepts each creation | The creation rule of the family |
| `config_entries(space, config)` | No entry | The derived entries of the `config` reply |

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the trait gained `declared` and `check_datum` ([decision 158](decision-register.md#decision-158)), and it lost `tail_read`. Before, the trait had 19 functions, among them `tail_read(&self, view, fired)`, the first read after a head row for a discipline that settles.*

**How the shared code calls it.**
Section 3.2 shows the calls of one operation.
The three required functions serve the head driver and the join windows `Head` and `Lanes`, and section 5.3 gives their contract.
A plan function gets the context `Cx`, and it stages each host operation through the staging functions of `Cx`.

A discipline whose record depends on the payload of a send checks that payload in `check_datum`, so its failure commits nothing.
A plan declares its element in `declared` only when a staging without fires of the program stages no COMM (`rholang/src/rust/interpreter/spaces/generic.rs:700-714`).
So rule R7 always has a fire to exclude.

A plan that stages a fire itself asks `Cx::excludes` before the fire (`rholang/src/rust/interpreter/spaces/generic.rs:1348-1354`).
Rigged replay stages a fire only when the record of the operation holds its COMM (rule R5).
Play skips each fire that rule R7 excluded.
The plan asks after each check that can refuse or fail the fire.
So rigged replay meets each error of play at the same place (rule R6).

On a `seq` space, the join engine first checks the claims of the fire with `Cx::check_fire_claims` (`rholang/src/rust/interpreter/spaces/join.rs:5175-5188`).
That function calls `SeqClaims::check`, which takes no claim and fails a refused claim with `SeqConcurrent` (`rholang/src/rust/interpreter/spaces/ephemeral.rs:355-371`).
The job then commits the operations that it staged and raises `SeqConcurrent`, in play and in rigged replay ([decision 158](decision-register.md#decision-158)).

**Why this form.**
The trait gives each plan a default, so an order discipline writes no plan.
A discipline overrides only the defaults that its rules change.
The queue overrides none (`rholang/src/rust/interpreter/spaces/disciplines/queue.rs:30-64`).
The bag replaces the three plans with the plans of the scan driver (`rholang/src/rust/interpreter/spaces/disciplines/bag.rs:38-111`).

### 3.5 The windows of a join

**Intuition.** A join binds one entry for each of its binds, and the binds can name several collections.
The join engine must know which entries of a collection a bind can take, and in which order.
This set with its order is the window of the collection.
The window is the selection rule of the discipline in the form that the join engine reads.

**Interface.** The constant `JOIN_WINDOW` names one of the five windows of the enum `JoinWindow` (`rholang/src/rust/interpreter/spaces/generic.rs:503-521`).
Table 14 lists them.
In the table, $`m`$ is the number of binds of one join on one collection.

*Table 14. The five windows.*

| Window | What a bind sees | Steps that the discipline gives | Built-in discipline |
|---|---|---|---|
| `Head` | The first $`m`$ entries of the head order of the records | `head`, `reaches_head` and `precedes` | Queue, stack, cell |
| `Lanes` | For each level, the first $`m`$ records that the lane of the bind sees | `send_level` and `receive_lane`, and the three head functions for the order of a level and of a lane | Priority queue |
| `Scan` | Each stored record, in pick order or in canonical order | None | Bag |
| `Classes` | Each stored record, in the order of `Scan`. A bind claims the whole class of its record. | `join_class_key` | Set |
| `Query` | For each bind, the records that its query makes eligible, in its selection order | The trait `QueryWindow` of `Discipline::Window` | VectorDB |

**The query window.**
The trait `QueryWindow` holds the steps of the window `Query` (`rholang/src/rust/interpreter/spaces/disciplines/query.rs:128-268`).
The kind gives its config, its key, its query and its rank as four associated types.
So the join engine reads the config of a kind, and it names no field of it.
The trait has 14 steps: 12 steps without a default body and 2 steps with one.
Section 6.5 explains each step with the code of the proof kind.

A discipline without the query window sets `type Window = NoQueryWindow`.
The enum `NoQueryWindow` has no value, and each of its steps fails closed (`rholang/src/rust/interpreter/spaces/disciplines/query.rs:273`).
A kind must write each step that has no default body.
So a kind that implements `QueryWindow` cannot forget a step, because its build then fails.
A kind that selects the window `Query` and sets `NoQueryWindow` builds, and each of its operations fails closed (section 6.12).

**The engine route.**
The join engine holds the complete plan of the query window: the search, the fire, the list, the park and the cascade.
A discipline with `ENGINE_ROUTE = true` sends each of its operations to the join engine ([decision 142](decision-register.md#decision-142)).
Such a kind writes the steps of its window and no plan.
No built-in discipline sets the constant.

**The data of a list.**
A receive in [list mode](glossary.md#list-mode) binds one value, which is a list of records.
Three shared functions build this value, so each kind builds a list in the same way.
Table 15 lists them.

*Table 15. The shared functions of the data of a list.*

| Function | Result | Lines |
|---|---|---|
| `payload_value(payload)` | The value of one payload: the datum of a send of one datum, or the list of the data of a send of several | `rholang/src/rust/interpreter/spaces/disciplines/query.rs:421-426` |
| `list_of(values)` | The list of the values, with the bit sets that the normalizer gives a list | `rholang/src/rust/interpreter/spaces/disciplines/query.rs:432-456` |
| `list_data(members, payload, value)` | The data that a list-mode bind sees: one value, the list of the values of the members in delivery order | `rholang/src/rust/interpreter/spaces/disciplines/query.rs:474-501` |

The function `list_data` also merges the random states of the members, and it gives the list no [seal](glossary.md#seal).
One more shared function, `retire_list_members`, retires the members of a fire in list mode (`rholang/src/rust/interpreter/spaces/disciplines/query.rs:372-417`).
It is not a step of the trait, so a kind cannot weaken it.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the list carries no seal, and no shared function tests the members of a list. Before, the list carried no cost authority, and the functions `list_pairs`, `members_admit` and `member_failures` made the item test of each member.*

### 3.6 The commit capture

**Intuition.** Some kinds keep a derived index outside the host, for example a search index.
The index must follow each commit, and it must never change a commit.
The commit capture gives a kind this one-way view.
The capture observes the stores of a plan, and after the commit it derives one value, the commit effect.

**Interface.** Two traits make the seam (`rholang/src/rust/interpreter/spaces/agent.rs:443-470`).
Table 16 lists their functions.
The function `Discipline::commit_capture(config)` gives the capture of a space, or `None`.

*Table 16. The functions of the commit capture and of the commit effect.*

| Function | Who calls it | Meaning |
|---|---|---|
| `CommitCapture::store(&mut self, index, channel, record, persistent)` | The staging functions of the plan | The plan stages the store of a record at the staged index `index`. |
| `CommitCapture::restart(&mut self)` | The plan, when it stages its operation again | The transaction discarded the staged operations, so the capture forgets its stores. |
| `CommitCapture::effect(&self, receipt)` | The finish of the transaction, after the commit | The effect of the committed transaction, or `None` |
| `CommitEffect::publish(self: Arc<Self>)` | The runtime, in play only | The kind applies the effect outside the host. |
| `CommitEffect::same(&self, other)` | The equality of two outcomes | True when `other` is an effect of the same type with an equal value |

**How the shared code calls it.**
The last step of section 3.2 gives the order of the calls.
The function `ReifiedRuntime::run_op` publishes the effect in play, before the transaction releases its [lock stripes](glossary.md#lock-stripe) (`rholang/src/rust/interpreter/reified/runtime.rs:256-260`).
So the effects of one space leave in commit order.
Rigged replay and reporting derive an effect and never publish it.

A publication runs while its transaction holds these stripes.
So an operation that needs one of these stripes waits until the publication returns.
For this reason, the mirror of the VectorDB family gives its batch to a bounded queue and never waits ([specification MR-4](specification.md#10-the-chromadb-mirror)).

**Why this form.**
No function of a capture returns an error.
So a capture cannot change the outcome of its transaction, and a derived index cannot enter consensus.
A plan records only its stores, and a fire that the plan may not stage becomes a store (rules R5 and R7).
The function `effect` reads the receipt, which tells what each row of the transaction did.

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): a plan records no datum of a fire. No commit turns a staged fire into a store. Before, a fire whose row deviated in native replay could store its datum.*

An effect is not a part of the state.
A program that reads the derived index must read it through a recorded process (KR-5).

### 3.7 The registry

**Intuition.** The registry is the one list of the kinds of a build.
A kind adds itself to the list with one static, and no shared file names the kind.

**Interface.** Table 17 lists the items of the registry (`rholang/src/rust/interpreter/spaces/families.rs:436-484` and lines 640-700 of the same file).

*Table 17. The items of the registry.*

| Item | Meaning |
|---|---|
| `SpaceKind { families, processes, services }` | One kind: its families, its system processes and the installer of its external services |
| `SPACE_KINDS` | The slice of the registered kinds. The linker fills it from each `#[distributed_slice(SPACE_KINDS)]` static. |
| `GenericSpace::new(outer, discipline)` | The agent of a family. It is a `const fn`, so the agent is a `static`. |
| `Family::new(agent, factory, constructor, required)` | One family: its agent, its factory channel, its [constructor schema](glossary.md#constructor-schema) and its required params |
| `Family::channel::<S, D>(op)` | The factory channel of the family of `S` and `D` with the op byte `op`. Its URN is `rho:space:<S::NAME>:<D::NAME>`. |
| `Family::aliased(self, aliases)` | The family with more URNs for its factory |
| `SystemChannel { urn, op, arity }` | A system channel: its URN, its op byte and its arity. Its [op channel](glossary.md#op-channel) has the id `[0xE0, op]`. |
| `check_space_kinds()` | The check of the registry. The node runs it at start, and a broken registry stops the start. |
| `install_space_services(is_validator)` | The call of the installer of each kind, at node start |

**How the shared code calls it.**
The function `Family::new` reads each other fact of a family from `S` and `D`.
These facts are the names, the send params, the query params, the qualifiers and the param rules.
The window, the creation rule and the config entries are facts of this list too.
So a kind states each of these facts one time, in its traits.

The function `Family::registered` gives the built-in families and then the families of each kind.
The factory, the family agent and the dispatch of system processes read the registry through such functions.

The check `check_space_kinds` refuses six faults.
Table 18 lists them (`rholang/src/rust/interpreter/spaces/families.rs:706-797`).

*Table 18. The faults that the registry check refuses.*

| Fault | Reason of the check |
|---|---|
| The factory of a family has another URN than the family | A program must reach the family under its own name. |
| A kind channel takes a reserved op byte | The op bytes of the built-in processes and of the markers are not free. |
| Two kind channels share one op byte | One op channel has one process. |
| Two channels have one URN, an alias included | One URN names one channel. |
| An alias does not start with the prefix of the space URNs | An alias is a factory URN. |
| A key of a constructor schema has no param rule | The factory must give each param its canonical form. |

**Why this form.**
The linker builds the list, so the list of a build is the set of the crates that the build links.
The node has no config flag for a kind.
A flag for a kind would let two validators run different kinds, which breaks rule KR-7.
The built-in families keep their own table, because the normalizer and the registry tests read it as an independent oracle ([decision 145](decision-register.md#decision-145)).

### 3.8 The kind handler

**Intuition.** A kind can bring a [system process](glossary.md#system-process), for example a function over its data.
The kind writes only the body of the process.
The shared code reads the call, checks its arity and produces the reply.

**Interface.** A `SpaceProcess` is a channel with a handler (`rholang/src/rust/interpreter/reified/system_processes.rs:230-291`).
The handler has one of two forms, and the form tells whether the process is a [recorded process](glossary.md#recorded-process).
Table 19 lists the forms.

*Table 19. The two forms of a kind handler.*

| Form | Type of the function | Play | Replay |
|---|---|---|---|
| `KindHandler::Plain` | It takes the runtime and the arguments. It gives `Result<Vec<Par>, InterpreterError>`. | Runs the handler | Runs the handler |
| `KindHandler::Recorded` | It takes the runtime and the arguments. It gives `Result<Vec<Par>, ServiceFailure>`. | Runs the service and records the reply | Delivers the record and never calls the service |

A handler sees only the arguments after the reply channel.
The arity of the channel counts the reply channel, so a process with one argument has the arity 2.
A recorded service fails with `ServiceFailure::BadArgument` or with `ServiceFailure::Failed`.
The shared code turns the failure into a reply with a fixed code and a fixed text.
So a failure never carries the text of a provider.

Three tests check the rules of a kind process ([decision 152](decision-register.md#decision-152)).
The test `a_call_with_a_wrong_argument_count_gets_no_reply` shows that a call with a wrong argument count gets no reply.
The test `a_persistent_send_to_the_plain_process_aborts_the_deploy` shows that a persistent send to a plain process aborts its deploy.
The test `a_recorded_process_replies_and_replays_a_failure` shows the two failure replies in play and in rigged replay.

**Why this form.**
A plain handler must be deterministic, because play and replay both run it.
A recorded service can be non-deterministic, because only play runs it.
The service gets no cost manager, so it cannot charge [phlo](glossary.md#phlo) (`rholang/src/rust/interpreter/reified/system_processes.rs:271-279`).
The form is a type, so a kind cannot record a reply in a wrong way.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the service gets no `CostManager`, the cost manager of `ca-canary`. Before, it got no `RuntimeBudget`, the budget of the old base.*

### 3.9 The constructor rules and the config entries

**Intuition.** A factory call can carry named params, for example a size.
The config record of the space stores them, and each later operation reads them.
So the node must store each param in one canonical form, and it must refuse each bad value before the space exists.

**Interface.** Three functions make the seam.
A param rule has the type `ParamCheck`, which is `fn(&Par) -> Option<Par>` (`rholang/src/rust/interpreter/spaces/factory/defaults.rs:88`).
It returns the canonical form of a good value, and `None` for a bad value.
The enum `ParamRule` of the kind prelude holds the rules of the built-in params, which a kind can reuse.

The factory applies nine gates to a constructor, in order (`rholang/src/rust/interpreter/spaces/factory/constructor.rs:8-30`).
Table 20 lists the gates that read a seam.

*Table 20. The gates of the factory that read a seam.*

| Gate | Check | Seam | Error |
|---|---|---|---|
| 3 | The family takes the qualifier. | `OuterStore::QUALIFIERS` | `BadConstructorArgument` |
| 6 | Each named param is in the schema of the family. | The schema of `Family::new` | `UnknownParam` |
| 7 | Each required param is present. | The required params of `Family::new` | `MissingParam` |
| 8 | The rule of each param accepts its value. | `Discipline::param_rule`, then `OuterStore::param_rule` | `InvalidParam` |
| 9 | The creation rule accepts the qualifier with the canonical params. | `Discipline::check_creation` | The error of the kind |

The function `Discipline::config_entries` gives derived entries of the `config` reply.
The handle method `config` adds them to the entries of its reply.

**Why this form.**
Each gate runs before the space exists, so a refused call creates nothing.
The rule of the discipline comes before the rule of the store, so a discipline can give a key a stricter rule.
The creation rule is a separate function, because it reads several params at one time and a param rule reads one.

### 3.10 The kind prelude

The kind prelude is the module `spaces::kind`, which exports each name that the declaration of a kind uses (`rholang/src/rust/interpreter/spaces/kind.rs:38-64`).
It holds export lines only.
A kind imports from it with one `use` line, as each worked example shows.

The kind prelude names no built-in store and no built-in discipline ([decision 126](decision-register.md#decision-126)).
A kind that builds on a built-in store imports that store from the module of the store.
A type of another crate is not in the kind prelude, for example `Par` of the crate `models`.

## 4. Decision procedure: which seam a kind needs

### 4.1 The procedure

The selection rule of a space decides its seams.
The selection rule is the answer to one question: which record does a receive meet?
Figure 2 shows the procedure, and Table 21 gives its rows with examples.

![Activity diagram. The procedure starts with the selection rule of the new space. Two questions come first. A protocol that a Rholang program can express leads to a user agent-backed space. A space that only restricts the data of a built-in family leads to a theory. Each other space is a native kind. The next question is the selection rule. A rule by order leads to the head window with the three head functions. A rule by level leads to the lanes window with the head functions and two steps. A rule by class leads to the classes window of a scan discipline, with the class key. A rule that takes each record leads to the scan window of a scan discipline. A rule by a query leads to the query window with the engine route and the steps of the trait QueryWindow. The node supports no rule by time and no merge rule of a kind, so the procedure stops there. After the window, five more questions add seams. A derived index adds the commit capture and a recorded process. A function for programs adds a kind handler. Constructor params add the param rules and the creation rule. A second URN adds an alias. A new layout of keys stops the procedure, because the join source is not open. The procedure ends with the registration of the kind and the run of the kind kit.](diagrams/59-kind-seam-decision.svg)

*Figure 2. Source: [diagrams/59-kind-seam-decision.puml](diagrams/59-kind-seam-decision.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

Do the steps in this order.

1. Write the selection rule of the space in one sentence.
2. Check the routes of Table 2. Stop when a program route gives the rule.
3. Find the row of Table 21 that has the rule.
4. Stop when the row says that the node does not support the rule. Section 10 gives the reason.
5. Select the window of the row, and write the steps that the window needs.
6. Answer each question of Table 22, and add the seam of each answer "yes".
7. Register the kind with one `SPACE_KINDS` static.
8. Run the kind kit over each family of the kind (section 8).

*Table 21. The selection rule of a space and its seam.*

| Selection rule | Examples | Seam | State |
|---|---|---|---|
| By order: the receive meets the head of an order. | A deque, a ring buffer, a bounded queue | A `Discipline` with the window `Head` | Open. Section 5 is the example. |
| By level: the receive meets the head of the best level that its lane sees. | A deadline queue | A `Discipline` with the window `Lanes`, the steps `send_level` and `receive_lane`, and the three head functions for the order of a level and of a lane | Open. The priority queue is the model. |
| By class: equal records form one class, and a receive takes the class. | A multiset with class claims | A scan discipline with the window `Classes` and the step `join_class_key` | Open. The set is the model. |
| Each record: a receive can meet each stored record. | A bag with a new payload rule | A scan discipline with the window `Scan` | Open. The bag is the model. |
| By a query: the receive names the records that it accepts, and ranks them. | Key ranges, fuzzy strings, spatial data, atoms of a knowledge base | A `Discipline` with the window `Query`, the engine route and a `QueryWindow` | Open. Section 6 is the example. |
| By a derived index: a search structure outside the host proposes records. | A full-text index, a nearest-neighbor mirror | The commit capture, with a recorded process for each read of the index | Open. The capture of section 6 is the example. |
| By type: the space accepts only the values of a theory. | Typed channels | The trait `SpaceTheory` of an existing family, and no new kind | Open for the builtin theories ([theory seam](theory-seam.md#4-the-builtin-theories)) |
| By a protocol that a program defines | An agent with its own rules | A user agent-backed space, and no new kind | Open ([Agent API, section 12](agent-api.md#12-user-agent-backed-spaces)) |
| By time: a record expires. | A cache with a time to live | None | Not supported. A plan has no block and no clock among its inputs (KR-2). |
| By a merge rule of its own | A counter that merges two branches | None | Not supported. Merge stays with the host. |

The scan disciplines implement the trait `ScanDiscipline`, and their plans are the functions of the scan driver (`rholang/src/rust/interpreter/spaces/disciplines/scan.rs:116-130`).
The [design](design.md#n112-the-scan-driver) describes the driver.

### 4.2 The other seams

The window is the main decision.
Table 22 lists the questions that add a seam to each kind of window.

*Table 22. The questions that add a seam.*

| Question | Seam for the answer "yes" |
|---|---|
| Does the factory take named params? | The schema of `Family::new`, and one param rule for each key |
| Can a combination of valid params be wrong? | `Discipline::check_creation` |
| Must the `config` reply show a derived value? | `Discipline::config_entries` |
| Does the store limit its keys, its payloads, its patterns or its qualifiers? | `OuterStore::check_key`, `check_payload`, `check_patterns` and `QUALIFIERS` |
| Does each side of a collection have a bound? | `Discipline::CAPACITY`, or `Discipline::bound` for a bound that the config gives |
| Does a send or a query take named params? | `Discipline::SEND_PARAMS`, `Discipline::QUERY_PARAMS` and `Discipline::check_values` |
| Must a program call a deterministic function of the kind? | A process with `KindHandler::Plain` |
| Must a program read a value from outside the host? | A process with `KindHandler::Recorded` |
| Does the kind keep a derived index? | `Discipline::commit_capture` |
| Does the kind start an external service? | The field `services` of `SpaceKind` |
| Does the factory need a second URN? | `Family::aliased` |
| Does the store need a layout of keys of its own? | None. The join source is not open (section 10). |

### 4.3 Two cautions

**A query kind scans.**
The step `eligible` of a query window reads the records of one channel and ranks them.
No index of the node is exact for the staged view.
So the work of one query grows with the number of the records of the channel.
Give each collection a record bound with `Discipline::bound`, as the VectorDB does with its `capacity` param.

**A derived index proposes and never decides.**
A derived index is outside consensus, so two validators can hold different indexes.
An index can give candidates through a recorded process, and the plan must decide over the records of the host.
The [mirror](glossary.md#mirror) of the VectorDB follows this rule ([decision 58](decision-register.md#decision-58)).

## 5. Worked example 1: an order discipline

This section builds a space kind from the first line of its file to its registration.
The kind is the test kind of `rholang/tests/reified_kind_plugin.rs`.
The file is an integration test of the crate `rholang`, so the compiler builds each chunk of this section.
An integration test sees only the public interface of the crate.
So the example uses no private item of a shared layer.

Table 23 lists the parts of the kind.

*Table 23. The parts of the first example.*

| Part | Name | What the part shows |
|---|---|---|
| Outer store | `plugmap` | A store with the routed layout and with one qualifier |
| Discipline | `plugqueue` | An order discipline with a constructor param |
| Family | `plugmap:queue` | The new store with a built-in discipline |
| Family | `hashmap:plugqueue` | A built-in store with the new discipline |
| Family | `plugmap:plugqueue` | The new store with the new discipline, and an alias of its factory |
| Process | `rho:plug:echo` | A recorded process |
| Installer | `install_plug_services` | The hook for the external services of a kind |

The example is small on purpose.
The discipline takes its order from the built-in queue, so each line of the kind is the use of one seam.
Section 5.3 tells what a discipline with an order of its own writes.

### 5.1 The file and its imports

A kind starts with its imports.
The authoring names of the declaration come from the [kind prelude](glossary.md#kind-prelude), in one `use` line.

*Chunk 5.1. The file and its imports: `rholang/tests/reified_kind_plugin.rs:17-56`.*

```rust
#[path = "support/mod.rs"]
mod support;

use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use linkme::distributed_slice;
use models::rhoapi::Par;
use models::rust::space_factory_urn::{SpaceFactoryUrn, SpaceInner, SpaceOuter, SpaceQualifier};
use models::rust::utils::{new_gbool_par, new_gint_par};
use rholang::rust::interpreter::reified::errors::ReifiedReduceError;
use rholang::rust::interpreter::reified::runtime::unavailable;
use rholang::rust::interpreter::reified::system_channels::{
    check_persistent_send, is_call_op, is_factory_op, is_recorded_process, packs_arguments,
};
use rholang::rust::interpreter::reified::system_processes::definitions;
use rholang::rust::interpreter::reified::vectordb_services::{uninstall, EmbedFailure};
use rholang::rust::interpreter::spaces::disciplines::queue::QueueDiscipline;
use rholang::rust::interpreter::spaces::factory::urn::{
    factory_capability, registered_kind_aliases,
};
use rholang::rust::interpreter::spaces::families::install_space_services;
// Changed by decision 138 (proof kind): the authoring names of the kind come from the prelude.
// The window of a discipline without the query window (`NoQueryWindow`) is one of them.
use rholang::rust::interpreter::spaces::kind::{
    Discipline, Family, GenericSpace, KindHandler, NoQueryWindow, Ordered, OuterStore, ParamCheck,
    ParamRule, ReifiedRuntime, ServiceFailure, Side, SpaceConfig, SpaceError, SpaceKind,
    SpaceProcess, SystemChannel, SPACE_KINDS,
};
use rholang::rust::interpreter::spaces::outer::hashmap::HashMapOuter;
use rholang::rust::interpreter::system_processes::non_deterministic_ops;
use serde::Serialize;
use support::family_programs::{
    DisciplineProfile, Profiles, StoreProfile, HASHMAP_STORE, QUEUE_DISCIPLINE,
};
use support::kind_kit;
use support::session::{Injections, Session};
```

Table 24 sorts the imports by their purpose.

*Table 24. The imports of the first example.*

| Lines of the file | Names | Purpose |
|---|---|---|
| 17 and 18 | `support` | The support modules of the test suites, with the kind kit and its rows |
| 21 to 24 | `Future`, `Pin`, `AtomicU8`, `Ordering`, `Arc` | The types of the service function and of the installer |
| 26 | `distributed_slice` | The attribute of the crate `linkme` that adds a static to a slice at link time |
| 27 and 28 | `Par`, `SpaceQualifier` | Types of the crate `models` that the traits name |
| 37 and 49 | `QueueDiscipline`, `HashMapOuter` | The built-in discipline and the built-in store that the kind builds on |
| 44 to 48 | The names of `spaces::kind` | The authoring names of the kind |
| 51 | `Serialize` | The bound of the type parameter of `Discipline::head` |
| 52 to 56 | `family_programs`, `kind_kit`, `session` | The rows of the kind kit, the kit and the test session |

Each other import serves only the assertions of the tests.

### 5.2 The store

**Intuition.** The store of the example differs from the HashMap store in one decision.
Its spaces take only the `default` qualifier.
So the implementation states a name and that one decision.

*Chunk 5.2. The store: `rholang/tests/reified_kind_plugin.rs:58-66`.*

```rust
/// The test store: the routed layout (the defaults of `OuterStore`), with the `default`
/// qualifier only.
#[derive(Clone, Copy, Debug, Default)]
struct PlugMap;

impl OuterStore for PlugMap {
    const NAME: &'static str = "plugmap";
    const QUALIFIERS: &'static [SpaceQualifier] = &[SpaceQualifier::Default];
}
```

A store is a unit struct, because a store holds no data.
The trait `OuterStore` requires `Default`, and the derive line gives it.

The constant `NAME` is the `outer` name of each family of the store.
The config record of a space holds the name, and the factory URN holds it too.
So the name must stay the same in each later release (KR-8).

The constant `QUALIFIERS` lists the qualifiers that a space of the store can have.
Gate 3 of the factory reads the list (Table 20).
A factory call with the `temp` qualifier then fails with `BadConstructorArgument`, and section 5.9 shows the test of this failure.

Each other item of the trait keeps its default.
So the store has the routed layout, and it accepts each key, each payload and each pattern.

### 5.3 The discipline

**Intuition.** An order discipline orders the entries of each side of a collection.
Only the head of a side interacts, and a head that does not match blocks the entries behind it.
This rule is [head-only matching](glossary.md#head-only-matching).
The head driver is the shared plan of each order discipline.
It asks the discipline three questions, and the three required functions of `Discipline` answer them.

Table 25 gives the questions, with the answers of the three built-in order disciplines.

*Table 25. The three questions of the head driver.*

| Function | Question | Queue | Stack | Cell |
|---|---|---|---|---|
| `head(side, entries)` | Which entry of a side interacts next? | The least order | The greatest order | The least order |
| `reaches_head(side, queued)` | Does a fresh element become the head of a side that holds `queued` entries? | Only when `queued` is 0 | Always | Always |
| `precedes(side, ord, head)` | Does an element with the order `ord` interact before a head with the order `head`? | When `ord < head` | When `ord > head` | Always |

The answers of the queue are in `rholang/src/rust/interpreter/spaces/disciplines/queue.rs:38-63`.
The answers of the stack are in `rholang/src/rust/interpreter/spaces/disciplines/stack.rs:79-104`.
The answers of the cell are in `rholang/src/rust/interpreter/spaces/disciplines/cell.rs:70-85`.
A cell holds at most one entry on each side, because it sets `CAPACITY` to `Some(1)`.

**The contract.** The driver relies on three properties of the answers.

1. The function `head` is a function of the set of the entries. The order of the slice `entries` must not change the result.
2. The function `reaches_head` answers for a fresh element, which is not an entry of its side yet. It reads only the number of the entries.
3. The function `precedes` answers for a re-issued persistent element, which keeps the order of its first round ([decision 43](decision-register.md#decision-43)). The driver calls it only for two different orders.

The first property is rule KR-2 for an order.
The hot store gives its lists in no fixed order: it inserts at the front, and a restart can load a list in another order.
So the queue takes the entry with the least pair of the order and the encoded bytes:

```math
\mathrm{head}(E) = \underset{e \in E}{\arg\min}\; \bigl(\mathit{ord}(e),\ \mathit{bytes}(e)\bigr)
```

Here $`E`$ is the set of the entries of one side, and $`e`$ is one entry.
$`\mathit{ord}(e)`$ is the order of the entry, and $`\mathit{bytes}(e)`$ is its bincode encoding.
The pairs compare in lexicographic order.
The bytes decide only between two entries with one order, which a well-formed collection does not hold.

The trait asks three small questions, and it does not ask for a comparator.
A comparator needs both elements as entries, but the element in flight is in no store.
So the driver asks about the element in flight with numbers only, and it decodes no entry for these two questions.

**How the driver uses the answers.** The outline below is the produce plan of the head driver, in the notation of section 3.2.
The datum `d` has the order `ord`, and `D` is the discipline.

```text
OFFER(d, ord):                                            ▷ the produce plan of the head driver
    if not ⟨The datum is at the head of the records⟩:
        stage Store(d), stop                              ▷ d waits at its place
    loop:
        W ← D.head(Waiters, the waiting continuations)
        if the side has no W: stage Store(d), stop
        if the pattern of W does not match d: stage Store(d), stop      ▷ W blocks
        stage Fire(d, W)
        if d is spent: stop
        if W stays: re-issue the produce, stop            ▷ a divergent pair
        if the transaction made FIRE_ROUND_CAP fires: re-issue the produce, stop
```

⟨The datum is at the head of the records⟩.
A fresh datum takes the answer of `reaches_head`.
A re-issued persistent datum is at the head when its side is empty, or when `precedes` holds for its order.

```text
    if d is fresh:
        at head ← D.reaches_head(Data, the number of the stored records)
    else:                                                 ▷ a re-issued persistent datum
        h ← D.head(Data, the stored records)
        at head ← the side has no h, or D.precedes(Data, ord, the order of h)
```

The datum is spent when it is not persistent and `W` does not peek.
The waiter `W` stays when it is persistent.
The matcher of the host decides each match.
The consume plan is the mirror of this plan: a continuation fires only from the head of the waiters, and else the plan parks it.

The outline shows the calls of the discipline, and it omits the other steps.
The functions `offer_head` and `receive_head` hold the full plans (`rholang/src/rust/interpreter/spaces/generic.rs:2610-2786`).
The function `Cx::at_head` holds the named step (`rholang/src/rust/interpreter/spaces/generic.rs:1614-1633`).

**The code.** The discipline of the example has the order of the queue, and it adds one constructor param.

*Chunk 5.3. The discipline: `rholang/tests/reified_kind_plugin.rs:68-101`.*

```rust
/// The test discipline: the queue, with the constructor param `depth`.
#[derive(Clone, Copy, Debug, Default)]
struct PlugQueue;

impl Discipline for PlugQueue {
    const NAME: &'static str = "plugqueue";
    const USES_COUNTER: bool = QueueDiscipline::USES_COUNTER;
    const SEND_PARAMS: &'static [&'static str] = QueueDiscipline::SEND_PARAMS;
    /// Added by decision 138: the test discipline has no query window, as the queue.
    type Window = NoQueryWindow;

    fn param_rule(key: &str) -> Option<ParamCheck> {
        match key {
            "depth" => Some(depth_rule),
            _ => None,
        }
    }

    fn head<T: Serialize>(
        &self,
        side: Side,
        entries: &[Ordered<'_, T>],
    ) -> Result<Option<usize>, SpaceError> {
        QueueDiscipline.head(side, entries)
    }

    fn reaches_head(&self, side: Side, queued: usize) -> bool {
        QueueDiscipline.reaches_head(side, queued)
    }

    fn precedes(&self, side: Side, ord: i64, head: i64) -> Result<bool, SpaceError> {
        QueueDiscipline.precedes(side, ord, head)
    }
}
```

Table 26 explains the items of the chunk.

*Table 26. The items of the discipline of the first example.*

| Item | Value | Reason |
|---|---|---|
| `NAME` | `"plugqueue"` | The `inner` name of each family of the discipline |
| `USES_COUNTER` | The value of the queue, which is `true` | The result of a queue depends on the order of its operations, so each operation bumps the counter (KR-9). |
| `SEND_PARAMS` | The value of the queue, which is the empty list | A send to a queue takes no named param. |
| `Window` | `NoQueryWindow` | The discipline keeps the head window, so it has no query window. |
| `param_rule` | A rule for the key `depth` | Section 5.4 gives the rule. |
| `head`, `reaches_head`, `precedes` | The answers of the queue | The discipline has the order of the queue. |

The three functions call the unit value `QueueDiscipline`.
Rust has no inheritance between two implementations of a trait.
So a variant of a built-in discipline delegates each required function in this way.
A kind with an order of its own writes the three functions itself, as the stack does.

The discipline overrides no plan.
So the head driver or the join engine plans each of its operations, and the kind writes no code that stages a host operation.

### 5.4 The param rule

A constructor param needs a key in the schema of its family and a param rule.
The function `param_rule` of chunk 5.3 gives the rule of the key `depth`.
The rule itself is one line.

*Chunk 5.4. The param rule of the param `depth`: `rholang/tests/reified_kind_plugin.rs:103-104`.*

```rust
/// The rule of `depth`: the rule of `size` (F7).
fn depth_rule(value: &Par) -> Option<Par> { ParamRule::Size.canonical(value) }
```

A param rule returns the canonical form of a good value, and `None` for each other value.
The rule of `depth` calls the built-in rule `ParamRule::Size`.
That rule accepts an integer from 1 to `i64::MAX`, and it returns the integer without bit sets (`rholang/src/rust/interpreter/spaces/factory/defaults.rs:171-177`).
A refused value fails the factory call with `InvalidParam`.

The comment of the chunk writes "(F7)".
This label names design choice F7 of [decision 39](decision-register.md#decision-39), which gives the rule of the Array param `size`.
The label is not the finding KF-7 of the kind seams plan.

The test discipline reads `depth` in no plan.
The param shows only the path of a constructor param.
The schema names the key, the rule gives the canonical form, and the config record stores the canonical form.
Section 6.3 shows a kind that reads its params in each operation.

### 5.5 The system channels

Each factory and each process of a kind has one system channel.
A program names the channel with a URN, and the op byte gives the channel its fixed id.

*Chunk 5.5. The system channels and the alias: `rholang/tests/reified_kind_plugin.rs:106-126`.*

```rust
const PLUGMAP_QUEUE_FACTORY: SystemChannel = SystemChannel {
    urn: "rho:space:plugmap:queue",
    op: 0x40,
    arity: 2,
};
const PLUG_ECHO: SystemChannel = SystemChannel {
    urn: "rho:plug:echo",
    op: 0x41,
    arity: 2,
};
const HASHMAP_PLUGQUEUE_FACTORY: SystemChannel = SystemChannel {
    urn: "rho:space:hashmap:plugqueue",
    op: 0x42,
    arity: 2,
};
/// Added by decision 138 (proof kind): the factory of the family `plugmap:plugqueue`.
/// `Family::channel` derives its URN from the names of the store and the discipline.
const PLUGMAP_PLUGQUEUE_FACTORY: SystemChannel = Family::channel::<PlugMap, PlugQueue>(0x43);

/// Added by decision 138 (proof kind): the alias of the factory of `plugmap:plugqueue`.
const PLUGGED_ALIAS: &str = "rho:space:plugged";
```

Table 27 explains the fields of a `SystemChannel`.

*Table 27. The fields of a system channel.*

| Field | Meaning | Rule |
|---|---|---|
| `urn` | The name that a program binds with `new` | The URN of a factory is `rho:space:<outer>:<inner>`, with the names of its family. |
| `op` | The second byte of the id of the op channel | The function `is_kind_op` must accept the byte: `0x26` to `0x2F`, `0x33` to `0xCF` or `0xE0` to `0xFE`. |
| `arity` | The number of the arguments of a call, with the reply channel | A factory has the arity 2: the reply channel and the constructor. |

The function `Family::channel` builds the channel of a factory at compile time.
It takes the URN from the constants `NAME` of the store and of the discipline.
Prefer this function to a literal, because its URN cannot differ from the names of the family.
The build stops when the two names do not fit the buffer of 64 bytes.

The first and the third constant of the chunk show the literal form of a factory channel.
The registry check compares each such URN with the names of its family.
The second constant is the channel of the process, which has one argument after its reply channel.

An alias is a second URN of a factory.
The constant `PLUGGED_ALIAS` holds the alias of the third family, and chunk 5.8 registers it.

### 5.6 The agents

The agent of a family is a value of the type `GenericSpace<S, D>`.

*Chunk 5.6. The agents of the three families: `rholang/tests/reified_kind_plugin.rs:128-134`.*

```rust
static PLUGMAP_QUEUE: GenericSpace<PlugMap, QueueDiscipline> =
    GenericSpace::new(PlugMap, QueueDiscipline);
static HASHMAP_PLUGQUEUE: GenericSpace<HashMapOuter, PlugQueue> =
    GenericSpace::new(HashMapOuter, PlugQueue);
/// Added by decision 138 (proof kind): the agent of the family `plugmap:plugqueue`. It joins
/// the test store and the test discipline, so both of its rows are rows of this kind.
static PLUGMAP_PLUGQUEUE: GenericSpace<PlugMap, PlugQueue> = GenericSpace::new(PlugMap, PlugQueue);
```

The function `GenericSpace::new` is a `const fn`, so an agent is a `static` that needs no start code.
The registry keeps a `&'static` reference to each agent.

The three statics show the three ways to form a family.
The first static joins the new store with the built-in queue.
The second static joins the built-in HashMap store with the new discipline.
The third static joins the new store with the new discipline.
The node forms no family by itself, so a kind declares one agent for each pair that it supports.

### 5.7 The installer and the recorded service

A kind can start external services, and it can bring system processes.
The example has one function of each kind.

*Chunk 5.7. The installer and the service of the recorded process: `rholang/tests/reified_kind_plugin.rs:136-156`.*

```rust
/// 0 before an install, 1 after an observer install, 2 after a validator install.
static INSTALLED: AtomicU8 = AtomicU8::new(0);

fn install_plug_services(is_validator: bool) {
    INSTALLED.store(1 + u8::from(is_validator), Ordering::SeqCst);
}

/// Changed by decision 145 (registry seams): the service of `rho:plug:echo`, a recorded process.
/// `echo!(ret, value)` replies `[value]` in play. The shared code of
/// `reified::system_processes` records the reply, and replay replies the recorded output.
fn plug_echo(
    _runtime: Arc<ReifiedRuntime>,
    args: Vec<Par>,
) -> Pin<Box<dyn Future<Output = Result<Vec<Par>, ServiceFailure>> + Send>> {
    Box::pin(async move {
        match args.as_slice() {
            [value] => Ok(vec![value.clone()]),
            _ => Err(ServiceFailure::BadArgument),
        }
    })
}
```

**The installer.** The node calls the installer of each kind one time at its start.
The argument tells whether the node is a validator.
An installer of a real kind starts the client of its external service there.
The installer of the example only writes a static, so a test can see the call.
No plan reads this static, so the static is not state of a space (KR-1).

**The service.** The function `plug_echo` is the service of the process `rho:plug:echo`.
It has the type `RecordedService`: it takes the runtime and the arguments, and it returns a boxed future.
The type is a `fn` pointer, so a `static` can hold it.
The arguments are the values after the reply channel.
The service returns the values of the reply, or a `ServiceFailure`.

In play, the shared code calls the service and records the reply on the produce event of the reply.
In replay, the shared code delivers the recorded reply, and it never calls the service (`rholang/src/rust/interpreter/reified/system_processes.rs:871-901`).
The echo is deterministic, so it does not need the recorded form.
The example uses the form to show the path of a service whose answer can change between two calls.

### 5.8 The registration

One static registers the kind.

*Chunk 5.8. The registration of the kind: `rholang/tests/reified_kind_plugin.rs:158-182`.*

```rust
#[distributed_slice(SPACE_KINDS)]
static PLUG_KIND: SpaceKind = SpaceKind {
    families: &[
        Family::new(&PLUGMAP_QUEUE, PLUGMAP_QUEUE_FACTORY, &[], &[]),
        Family::new(
            &HASHMAP_PLUGQUEUE,
            HASHMAP_PLUGQUEUE_FACTORY,
            &["depth"],
            &[],
        ),
        // Added by decision 138 (proof kind): the family with an alias (`Family::aliased`).
        Family::new(
            &PLUGMAP_PLUGQUEUE,
            PLUGMAP_PLUGQUEUE_FACTORY,
            &["depth"],
            &[],
        )
        .aliased(&[PLUGGED_ALIAS]),
    ],
    processes: &[SpaceProcess {
        channel: PLUG_ECHO,
        handler: KindHandler::Recorded(plug_echo),
    }],
    services: Some(install_plug_services),
};
```

The attribute `#[distributed_slice(SPACE_KINDS)]` adds the static to the slice `SPACE_KINDS` at link time.
No shared file names the kind, and no function call registers it.

The function `Family::new` takes four arguments: the agent, the factory channel, the constructor schema and the required params.
The first family has no param.
The two other families take the optional param `depth`.
The function reads each other fact of a family from the traits of its store and of its discipline.

The method `aliased` gives the third family its alias.
The field `processes` holds the one process of the kind, and the variant `KindHandler::Recorded` makes it a recorded process.
The field `services` holds the installer.

Write the keys of a schema list and of a required list in bytewise order.
The factory reports the first missing required param in the order of the list.

### 5.9 The kind in a program

A program uses the kind as it uses a built-in family.
The Rholang text of the test is a string constant of the file.

*Chunk 5.9. The program of the run test: `rholang/tests/reified_kind_plugin.rs:367-382`.*

```rust
const PROGRAM: &str = r#"new plugmap(`rho:space:plugmap:queue`), plugqueue(`rho:space:hashmap:plugqueue`),
  echo(`rho:plug:echo`), gsa(`rho:space:getSpaceAgent`), equal(`rho:assert:assertEqual`) in {
  for (@e <- echo!?(9)) { @"rrs-127-echo"!(e) } |
  for (m <- plugmap!?("default")) {
    for (@capability <- gsa!?(*m)) {
      for (@same <- equal!?(capability, *plugmap)) { @"rrs-127-agent-plugmap"!(same) }
    } |
    for (a <- m!?("gensym")) { a!(7) | for (@x <- a) { @"rrs-127-plugmap"!(x) } }
  } |
  for (q <- plugqueue!?("default"; depth=2)) {
    for (@capability <- gsa!?(*q)) {
      for (@same <- equal!?(capability, *plugqueue)) { @"rrs-127-agent-plugqueue"!(same) }
    } |
    for (b <- q!?("gensym")) { b!(8) | for (@y <- b) { @"rrs-127-plugqueue"!(y) } }
  }
}"#;
```

The program binds the two factory URNs and the process URN with `new`.
It calls the process with the value 9.
It creates a space `m` of the family `plugmap:queue` and a space `q` of the family `hashmap:plugqueue`.
For each space, it asks the process `rho:space:getSpaceAgent` for the agent of the space.
It compares the reply with the factory.
It then draws a name of the space with `gensym`, sends one value on the name, and receives the value.

*Chunk 5.10. The run test: `rholang/tests/reified_kind_plugin.rs:393-432`.*

```rust
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kind_registered_in_a_test_runs_its_spaces() {
    let mut session = Session::new().await;
    session.run(PROGRAM, "rrs-127 plug-in kind").await;
    assert_eq!(
        session.sole("rrs-127-echo").await,
        new_gint_par(9, Vec::new(), false)
    );
    assert_eq!(
        session.sole("rrs-127-plugmap").await,
        new_gint_par(7, Vec::new(), false)
    );
    assert_eq!(
        session.sole("rrs-127-plugqueue").await,
        new_gint_par(8, Vec::new(), false)
    );
    for channel in ["rrs-127-agent-plugmap", "rrs-127-agent-plugqueue"] {
        assert_eq!(
            session.sole(channel).await,
            new_gbool_par(true, Vec::new(), false),
            "{channel}"
        );
    }
    session
        .fail_with(
            "new plugmap(`rho:space:plugmap:queue`) in { for (m <- plugmap!?(\"temp\")) { Nil } }",
            "rrs-127 plug-in qualifier",
            &Injections::new(),
            &["BadConstructorArgument"],
        )
        .await;
    session
        .fail_with(
            "new p(`rho:space:hashmap:plugqueue`) in { for (q <- p!?(\"default\"; depth=0)) { Nil } }",
            "rrs-127 plug-in param",
            &Injections::new(),
            &["InvalidParam"],
        )
        .await;
}
```

The method `Session::run` runs one deploy through `Session::deploy_full`, and the deploy must succeed (`rholang/tests/support/session.rs:336-345`).
The method `Session::deploy_full` plays the deploy, and rigged replay then certifies the deploy from its pre-state (`rholang/tests/support/session.rs:189-193`).
So each assertion of the test holds for play and for replay.

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): rigged replay certifies each deploy of a session. Before, native replay certified it.*
Table 28 lists the results that the test expects.

*Table 28. The results of the run test.*

| Action of the program | Expected result | Seam that gives the result |
|---|---|---|
| `echo!?(9)` | The value 9 | The recorded process |
| A send of 7 and a receive in the space `m` | The value 7 | The store `plugmap` with the built-in queue |
| A send of 8 and a receive in the space `q` | The value 8 | The discipline `plugqueue` with the head driver |
| The agent check of each space | `true` | The registry |
| A factory call of `plugmap:queue` with the qualifier `temp` | The error `BadConstructorArgument` | `OuterStore::QUALIFIERS` |
| A factory call of `hashmap:plugqueue` with `depth=0` | The error `InvalidParam` | The param rule of `depth` |

### 5.10 The alias

The third family has the alias `rho:space:plugged`.
A second program uses the alias.

*Chunk 5.11. The program of the alias test: `rholang/tests/reified_kind_plugin.rs:295-308`.*

```rust
/// Added by decision 138 (proof kind): a program over the alias of the family
/// `plugmap:plugqueue`. It compares the capability of the alias with the capability of the
/// family. Then it creates a space through the alias, and it sends the agent check and the
/// config of that space.
const ALIAS_PROGRAM: &str = r#"new plugged(`rho:space:plugged`), family(`rho:space:plugmap:plugqueue`),
  gsa(`rho:space:getSpaceAgent`), equal(`rho:assert:assertEqual`) in {
  for (@same <- equal!?(*plugged, *family)) { @"rrs-138-alias-capability"!(same) } |
  for (space <- plugged!?("default"; depth=2)) {
    for (@capability <- gsa!?(*space)) {
      for (@same <- equal!?(capability, *family)) { @"rrs-138-alias-agent"!(same) }
    } |
    for (@config <- space!?("config")) { @"rrs-138-alias-config"!(config) }
  }
}"#;
```

The test `an_alias_of_a_kind_family_names_the_factory_of_its_family` runs this program (`rholang/tests/reified_kind_plugin.rs:310-365`).
It checks three facts.

- The alias has the channel and the body reference of the factory of its family.
- A program sees one capability under both URNs.
- The config of a space that the alias creates names the family and not the alias.

So an alias adds a name for programs, and it adds no family.
The same test checks the default of the commit capture: the discipline gives no capture, so no commit publishes an effect.

### 5.11 The rows of the kind kit

The kind kit checks each family of a kind against the consensus tasks of section 2.4.
A kind gives the kit one row for its store and one row for its discipline.

*Chunk 5.12. The rows of the kind for the kind kit: `rholang/tests/reified_kind_plugin.rs:184-203`.*

```rust
/// Added by decision 146 (kind kit): the row of the test store. The store keeps the routed
/// layout of the HashMap store, so it takes the texts of that row.
static PLUGMAP_STORE: StoreProfile = StoreProfile {
    name: PlugMap::NAME,
    ..HASHMAP_STORE
};

/// Added by decision 146 (kind kit): the row of the test discipline. The discipline is the
/// queue with the param `depth`, so it takes the texts of the queue row.
static PLUGQUEUE_DISCIPLINE: DisciplineProfile = DisciplineProfile {
    name: PlugQueue::NAME,
    params: "depth=2",
    ordered: PlugQueue::USES_COUNTER,
    ..QUEUE_DISCIPLINE
};

/// Added by decision 146 (kind kit): the built-in rows with the two rows of the test kind.
fn plug_profiles() -> Profiles {
    Profiles::built_in().with(&[&PLUGMAP_STORE], &[&PLUGQUEUE_DISCIPLINE])
}
```

The store of the example keeps the routed layout of the HashMap store.
So its row takes each text of the HashMap row, and it changes only the name.
The discipline of the example is the queue with one param.
So its row takes the texts of the queue row, and it gives the name, the params and the field `ordered`.
The field `ordered` reads `USES_COUNTER`, so the kit runs the merge check that fits the discipline.

*Chunk 5.13. The call of the kind kit: `rholang/tests/reified_kind_plugin.rs:384-391`.*

```rust
/// Added by decision 146 (kind kit, finding F11): the kind kit over the families of the test
/// kind. The suite gives it one store row and one discipline row. The kind gets each
/// cross-cutting check with one line (`kind_kit::run`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kind_registered_in_a_test_passes_the_kind_kit() {
    let families: Vec<&'static Family> = PLUG_KIND.families.iter().collect();
    kind_kit::run(&plug_profiles(), &families).await;
}
```

The one call `kind_kit::run` runs the six checks of the kit over the three families of the kind.
Section 8 describes the rows and the checks.

### 5.12 The registry test and the list of the chunks

The test `a_kind_registered_in_a_test_plugs_into_the_registry` checks the registry of this test binary (`rholang/tests/reified_kind_plugin.rs:205-285`).
Table 29 lists what the test checks.

*Table 29. The assertions of the registry test.*

| Assertion | Meaning |
|---|---|
| The slice `SPACE_KINDS` holds 2 kinds. | The binary links the kind of the VectorDB services and the test kind. |
| The registry holds 35 families, 35 URNs and 35 op bytes. | The 32 built-in families and the 3 families of the kind have distinct URNs and op bytes. |
| The registry holds 36 body references. | Each factory and the process have one each. The alias adds none. |
| Each factory of the kind is a factory op and a call op, and it refuses a persistent send. | The shared predicates read the registry, so a kind factory behaves as a built-in factory. |
| The process is a call op and a recorded process. | The form `KindHandler::Recorded` gives both facts. |
| The definitions end with the three factories in op order, then the alias, then the process. | The order of the definitions is a function of the registry. |

The test `a_kind_registered_in_a_test_installs_its_services` calls `install_space_services(false)`.
It checks that the installer of the kind ran for a node that is not a validator.

Table 30 lists the chunks of this section in the order of the file.
The chunks hold each line of the declaration, from line 58 to line 182.
The lines between two chunks of the declaration are blank.

*Table 30. The chunks of the first example in file order.*

| Lines | Chunk | Content |
|---|---|---|
| 17 to 56 | 5.1 | The imports |
| 58 to 66 | 5.2 | The store |
| 68 to 101 | 5.3 | The discipline |
| 103 to 104 | 5.4 | The param rule |
| 106 to 126 | 5.5 | The system channels and the alias |
| 128 to 134 | 5.6 | The agents |
| 136 to 156 | 5.7 | The installer and the service |
| 158 to 182 | 5.8 | The registration |
| 184 to 203 | 5.12 | The rows of the kind kit |
| 293 to 306 | 5.11 | The program of the alias test |
| 365 to 380 | 5.9 | The program of the run test |
| 382 to 389 | 5.13 | The call of the kind kit |
| 391 to 430 | 5.10 | The run test |

The kind holds no plan, no lock code and no code for replay, merge, checkpoint or cost.
No file of the crates `rholang`, `rspace++`, `models`, `casper` and `node` outside this test file names the kind.

## 6. Worked example 2: a query-selected kind

This section builds the proof kind `PlugRange` of `rholang/tests/reified_query_kind_plugin.rs`.
A record of the kind holds one integer key.
A receive selects records by a range of keys and by the distance of a key to a point.
The kind writes the steps of a query window and no plan.
It is the evidence that a query-selected kind needs no edit of a shared file ([decision 138](decision-register.md#decision-138)).

Table 31 lists the seams that the kind uses.

*Table 31. The seams of the second example.*

| Seam | Use in the kind | Section |
|---|---|---|
| `Discipline::param_rule` | The rules of the params `floor`, `ceiling`, `unit` and `publish` | 6.3 |
| `Discipline::ENGINE_ROUTE` | Each operation runs in the join engine. | 6.4 |
| `QueryWindow` | 12 steps of the query window | 6.5 |
| `list_data` | The data of a list-mode bind | 6.5.7 |
| `Discipline::check_values` | The count of the points of a query | 6.6 |
| `Discipline::check_creation` | The rule that `floor` is not above `ceiling` | 6.7 |
| `Discipline::config_entries` | The entry `domain` of the `config` reply | 6.7 |
| `Discipline::commit_capture` | A capture that counts the publishes of its commits | 6.8 |
| `KindHandler::Plain` | The process `rho:plugrange:rank` | 6.9 |
| `KindHandler::Recorded` | The process `rho:plugrange:published` | 6.9 |
| `Family::channel` and `Family::aliased` | The factory channel and the alias `rho:space:plugrange` | 6.10 |

### 6.1 The task

**The space.** A program creates a range space with three required params.
The test constructor is `"default"; ceiling=99, floor=0, unit="points"`.
The params `floor` and `ceiling` give the domain of the keys, and `unit` is a text that names the unit of a key.
The optional param `publish` turns on the commit capture of section 6.8.

**The records.** A send stores its payload as a record.
A record has a key when its payload is one integer of the domain.
Each other record has no key, and no query selects it.

**The queries.** A receive names its query after the operator `~`.
Table 32 lists the forms of a query, with texts of the tests.

*Table 32. The forms of a query of a range space.*

| Receive of a test | Form | Meaning |
|---|---|---|
| `for (@x <- a ~ (6)) { … }` | A point | The record with the key nearest to 6 |
| `for (@x <- a ~ (; lo=7, hi=9)) { … }` | A range | A record with a key from 7 to 9 |
| `for (@x <- a ~ (9; lo=0, hi=4)) { … }` | A point with a range | The record of the range with the key nearest to 9 |
| `for (@list <- a ~ (5; k=2)) { … }` | A list of `k` records | The list of the 2 records nearest to 5 |
| `for (@list <- a ~ (; results="all")) { … }` | A list of all records | The list of each record with a key |
| `for (@x <- a) { … }` | No query | A record of the collection, with or without a key |

**The model.** Table 33 defines the symbols of the selection.

*Table 33. The symbols of the selection of a range space.*

| Symbol | Meaning |
|---|---|
| $`f`$, $`c`$ | The params `floor` and `ceiling` of the space, with $`f \le c`$ |
| $`R`$ | The records of one collection in the staged view, with the element in flight when one exists |
| $`\mathrm{key}(r)`$ | The key of the record $`r`$: the integer $`n`$ when the payload of $`r`$ is the one integer $`n`$ and $`f \le n \le c`$. Each other record has no key. |
| $`\ell`$, $`h`$ | The bounds `lo` and `hi` of a query. A missing bound is $`f`$ or $`c`$. |
| $`p`$ | The point of a query, when the query has one |
| $`\beta`$ | The base order of the records: the pick order or the canonical order of the host |
| $`\mathrm{pos}_{\beta}(r)`$ | The position of the record $`r`$ in the base order |

A query $`q`$ makes a record eligible when the record has a key in the range of the query:

```math
\mathrm{El}(q, R) = \{\, r \in R : \mathrm{key}(r) \text{ exists and } \ell \le \mathrm{key}(r) \le h \,\}
```

A query with a point ranks each eligible record by the distance of its key to the point:

```math
\mathrm{rank}_{q}(r) = \lvert \mathrm{key}(r) - p \rvert
```

The selection order $`\prec_{q}`$ puts the least rank first, and two records with one rank keep their base order:

```math
r \prec_{q} r' \iff \bigl(\mathrm{rank}_{q}(r),\ \mathrm{pos}_{\beta}(r)\bigr) <_{\mathrm{lex}} \bigl(\mathrm{rank}_{q}(r'),\ \mathrm{pos}_{\beta}(r')\bigr)
```

Here $`<_{\mathrm{lex}}`$ compares two pairs in lexicographic order.
A query without a point ranks no record, so its selection order is the base order.
A single-mode receive takes the first record of the selection order that its pattern binds.
A list-mode receive takes the first $`\min(k, n)`$ records, where $`n`$ is the number of the eligible records.

**A worked selection.** The helper of scenario 1 sends the records 3, 5 and 8 and then runs three queries.

*Chunk 6.1. The single-mode queries of scenario 1: `rholang/tests/reified_query_kind_plugin.rs:928-950`.*

```rust
async fn check_single_queries(session: &mut Session, space: &Space, label: &str) {
    session
        .run(
            &with_space("a!(3) | a!(5) | a!(8)"),
            &format!("{label} sends"),
        )
        .await;
    for (query, shape, taken, left) in [
        ("(6)", "point", 5, vec![3, 8]),
        ("(; lo=7, hi=9)", "range", 8, vec![3]),
        ("(9; lo=0, hi=4)", "both", 3, Vec::new()),
    ] {
        let out = format!("{label}-{shape}");
        session
            .run(
                &with_space(&format!(r#"for (@x <- a ~ {query}) {{ @"{out}"!(x) }}"#)),
                &out,
            )
            .await;
        assert_eq!(session.sole(&out).await, integer(taken), "{out}");
        assert_eq!(stored_keys(session, space, &space.a).await, left, "{out}");
    }
}
```

Table 34 computes each result with the model.

*Table 34. The three queries of the helper.*

| Query | Records before | Eligible keys | Ranks | Key that the receive takes | Keys that stay |
|---|---|---|---|---|---|
| `(6)` | 3, 5, 8 | 3, 5, 8 | 3, 1, 2 | 5 | 3, 8 |
| `(; lo=7, hi=9)` | 3, 8 | 8 | None | 8 | 3 |
| `(9; lo=0, hi=4)` | 3 | 3 | 6 | 3 | None |

Each record that a receive takes is the only candidate of its rank.
So no pick decides a result of the helper.

### 6.2 The file and its imports

*Chunk 6.2. The file and its imports: `rholang/tests/reified_query_kind_plugin.rs:40-83`.*

```rust
#[path = "support/mod.rs"]
mod support;

use std::any::Any;
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use linkme::distributed_slice;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{BindPattern, Expr, ListParWithRandom, Par};
use models::rust::reified::validation::{K_KEY, RESULTS_ALL, RESULTS_KEY};
use models::rust::space_factory_urn::SpaceQualifier;
use models::rust::utils::{new_gint_par, new_gstring_par};
use rholang::rust::interpreter::matcher::r#match::data_size;
use rholang::rust::interpreter::rho_runtime::RhoRuntime;
use rholang::rust::interpreter::spaces::disciplines::query::NO_QUERY_WINDOW;
use rholang::rust::interpreter::spaces::kind::{
    list_data, CommitCapture, CommitEffect, Discipline, Eligible, EligibleOrder, Family, Flight,
    GenericSpace, InterpreterError, JoinWindow, KindHandler, ListFire, Mode, NativeSpace,
    NoQueryWindow, Ordered, ParDatum, ParSpaceReceipt, ParamCheck, ParamRule, QueryParams,
    QueryWindow, ReifiedRuntime, ServiceFailure, Side, SpaceConfig, SpaceError, SpaceKind,
    SpaceProcess, StoreView, SystemChannel, WaiterPolicy, POSITIONAL_QUERY_KEY, SPACE_KINDS,
};
use rholang::rust::interpreter::spaces::outer::hashmap::HashMapOuter;
use rholang::rust::interpreter::spaces::record::{
    continuation_policy_slots, datum_ord, unwrap_datum, wrap_datum,
};
use rspace_plus_plus::rspace::internal::Datum;
use rspace_plus_plus::rspace::space_store_handle::canonical_data_order_with;
use rspace_plus_plus::rspace::trace::event::Event;
use serde::Serialize;
use support::blocks::{self, BlockFamily};
use support::family_programs::{space_program, BlockParts, DisciplineProfile, Part, Profiles};
use support::kind_kit;
use support::certify::{assert_reproduces, certify, fresh_play, logged_space_channels, space_event, Chain, Played, AMPLE_LIMIT};
use support::session::{
    comms_on, data_channel, setup_source, with_space, Injections, Session, Space,
};
```

Table 35 lists the imports that the declaration of the kind uses.
Each other import serves only the tests.

*Table 35. The imports of the declaration of the second example.*

| Lines of the file | Names | Purpose |
|---|---|---|
| 43 to 48 | `Any`, `BTreeMap`, `Future`, `Pin`, `AtomicUsize`, `Ordering`, `Arc` | The downcast of an effect, the maps of params, the handlers and the test counters |
| 50 | `distributed_slice` | The registration |
| 51 to 55 | `ExprInstance`, `Expr`, `BindPattern`, `ListParWithRandom`, `Par`, `K_KEY`, `RESULTS_ALL`, `RESULTS_KEY`, `SpaceQualifier`, `new_gint_par`, `new_gstring_par` | Types, names and two par builders of the crate `models` that the declaration uses |
| 59 to 65 | The names of `spaces::kind` | The authoring names of the kind |
| 66 | `HashMapOuter` | The built-in store of the family |
| 67 to 69 | `datum_ord`, `unwrap_datum`, `wrap_datum` | The functions of the [record envelope](glossary.md#record-envelope), from the module `spaces::record` |
| 70 and 71 | `Datum`, `canonical_data_order_with` | The stored datum of the host and the canonical order with one more element, from the crate `rspace_plus_plus` |
| 73 | `Serialize` | The bound of the type parameter of `Discipline::head` |

The kind brings no store.
Its family runs on the built-in HashMap store, and the kind prelude names no built-in store.
So the store comes from its own module.

### 6.3 The params and the config

The kind reads its params in each operation.
So it gives the params one typed form, and one function builds that form.

*Chunk 6.3. The names of the params and of the query keys: `rholang/tests/reified_query_kind_plugin.rs:93-117`.*

```rust
/// Added by decision 138 (proof kind): the constructor param of the least key of a space.
const FLOOR_PARAM: &str = "floor";

/// Added by decision 138 (proof kind): the constructor param of the greatest key of a space.
const CEILING_PARAM: &str = "ceiling";

/// Added by decision 138 (proof kind): the constructor param of the unit of the keys, a text.
const UNIT_PARAM: &str = "unit";

/// Added by decision 138 (proof kind): the optional constructor param of the commit capture, a
/// flag. Only a space with `publish = true` has a capture.
const PUBLISH_PARAM: &str = "publish";

/// Added by decision 138 (proof kind): the query param of the least key of a range.
const LO_KEY: &str = "lo";

/// Added by decision 138 (proof kind): the query param of the greatest key of a range.
const HI_KEY: &str = "hi";

/// Added by decision 138 (proof kind): the key of the derived entry of the `config` reply.
const DOMAIN_ENTRY: &str = "domain";

/// Added by decision 142 (engine route): the error of a head function of the kind. Each operation
/// runs in the join engine, which asks no head of a collection of the query window.
const NO_HEAD_ORDER: &str = "a collection of the query window has no head order";
```

The first four constants are the keys of the constructor schema.
The constants `LO_KEY` and `HI_KEY` are query keys of a receive.
The keys `k` and `results` of list mode come from the crate `models`, because the normalizer checks each literal value of these two keys.

*Chunk 6.4. The writers and the readers of a par: `rholang/tests/reified_query_kind_plugin.rs:119-154`.*

```rust
/// The integer `value` as a par.
fn integer(value: i64) -> Par { new_gint_par(value, Vec::new(), false) }

/// The text `value` as a par.
fn text(value: &str) -> Par { new_gstring_par(value.to_string(), Vec::new(), false) }

/// The integer of `par`, when `par` is exactly one integer in its canonical form. The kind
/// writes this reader itself, because the prelude gives no reader of a par.
fn integer_of(par: &Par) -> Option<i64> {
    match par.exprs.as_slice() {
        [Expr {
            expr_instance: Some(ExprInstance::GInt(value)),
        }] if *par == integer(*value) => Some(*value),
        _ => None,
    }
}

/// The text of `par`, when `par` is exactly one text in its canonical form.
fn text_of(par: &Par) -> Option<&str> {
    match par.exprs.as_slice() {
        [Expr {
            expr_instance: Some(ExprInstance::GString(value)),
        }] if *par == text(value) => Some(value.as_str()),
        _ => None,
    }
}

/// The flag of `par`, when `par` holds one flag.
fn flag_of(par: &Par) -> Option<bool> {
    match par.exprs.as_slice() {
        [Expr {
            expr_instance: Some(ExprInstance::GBool(value)),
        }] => Some(*value),
        _ => None,
    }
}
```

The readers `integer_of` and `text_of` accept a par only in its canonical form.
The function `integer_of` builds the canonical par of the integer again and compares it with the argument.
So a par with a second expression, or with a different value in another field, is not an integer for the kind.
So each par that the kind accepts as an integer is the canonical par of that integer.
The reader `flag_of` accepts each par whose expressions are exactly one flag.
It reads only the param `publish`, which the rule of the param already made canonical.

*Chunk 6.5. The param rules of the kind: `rholang/tests/reified_query_kind_plugin.rs:156-164`.*

```rust
/// Added by decision 138 (proof kind): the rule of `floor` and of `ceiling`, one integer.
fn bound_rule(value: &Par) -> Option<Par> { integer_of(value).map(integer) }

/// Added by decision 138 (proof kind): the rule of `unit`, one text.
fn unit_rule(value: &Par) -> Option<Par> { text_of(value).map(text) }

/// Added by decision 138 (proof kind): the rule of `publish`, a flag. The prelude gives the rule
/// of a flag (`ParamRule::Cyclic`).
fn publish_rule(value: &Par) -> Option<Par> { ParamRule::Cyclic.canonical(value) }
```

Each rule returns the canonical form of a good value.
The rule of `publish` reuses the built-in rule of a flag.

*Chunk 6.6. The typed config of a range space: `rholang/tests/reified_query_kind_plugin.rs:166-214`.*

```rust
/// Added by decision 138 (proof kind): the params of a range space. The config owns the text of
/// its unit, so it is `Clone` and not `Copy`. So the kind shows that the engine needs no `Copy`
/// config.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RangeConfig {
    /// The least key of the space.
    floor: i64,
    /// The greatest key of the space.
    ceiling: i64,
    /// The unit of the keys.
    unit: String,
}

impl RangeConfig {
    /// The config of the canonical params `params`. The creation rule and the window read the
    /// params through this one function. A space whose `floor` is above its `ceiling` has no
    /// key, so that pair fails with `InvalidParam`.
    fn of(params: &BTreeMap<String, Par>) -> Result<RangeConfig, SpaceError> {
        let bound = |key: &str| params.get(key).and_then(integer_of);
        let unit = params.get(UNIT_PARAM).and_then(text_of);
        match (bound(FLOOR_PARAM), bound(CEILING_PARAM), unit) {
            (Some(floor), Some(ceiling), Some(unit)) => match floor <= ceiling {
                true => Ok(RangeConfig {
                    floor,
                    ceiling,
                    unit: unit.to_string(),
                }),
                false => Err(SpaceError::InvalidParam {
                    key: CEILING_PARAM.to_string(),
                }),
            },
            _ => Err(SpaceError::Inconsistent(
                "a range space has a malformed param",
            )),
        }
    }

    /// The key of the payload `payload`: its one integer, when it lies in the domain of the
    /// space. Every other payload has no key, so no query selects its record.
    fn key_of(&self, payload: &ListParWithRandom) -> Option<i64> {
        match payload.pars.as_slice() {
            [single] => integer_of(single).filter(|key| (self.floor..=self.ceiling).contains(key)),
            _ => None,
        }
    }

    /// The text of the derived config entry `domain`: the bounds and the unit of the space.
    fn domain(&self) -> String { format!("{}..={} {}", self.floor, self.ceiling, self.unit) }
}
```

The function `RangeConfig::of` is the one reader of the params.
The creation rule calls it when the factory creates a space, and the window calls it in each operation.
So the two callers cannot read the params in two different ways.
A config with `floor` above `ceiling` fails with `InvalidParam` for the key `ceiling`.

The function `key_of` is the function $`\mathrm{key}`$ of the model.
The function `domain` gives the text of the derived config entry of section 6.7.

### 6.4 The discipline: constants, rules and the engine route

*Chunk 6.7. The discipline and its constants: `rholang/tests/reified_query_kind_plugin.rs:274-295`.*

```rust
/// Added by decision 138 (proof kind): the discipline of the proof kind. A collection holds
/// records with one integer key each, and a receive selects them by a query.
#[derive(Clone, Copy, Debug, Default)]
struct PlugRange;

impl Discipline for PlugRange {
    const NAME: &'static str = "plugrange";
    /// A collection of the kind has no order, so no operation bumps a counter.
    const USES_COUNTER: bool = false;
    /// A send has no named param. The key of a record is its payload.
    const SEND_PARAMS: &'static [&'static str] = &[];
    /// The named params of a query: the two bounds of the range, and the two keys of list mode.
    const QUERY_PARAMS: &'static [&'static str] = &[HI_KEY, K_KEY, LO_KEY, RESULTS_KEY];
    /// A receive selects by a query, so the joins of the kind take the query window.
    const JOIN_WINDOW: JoinWindow = JoinWindow::Query;
    /// Added by decision 138: the discipline gives the steps of its query window itself.
    type Window = Self;
    /// Added by decision 142 (engine route): each operation of the kind runs in the join engine.
    /// So the kind writes the steps of its window and no plan.
    const ENGINE_ROUTE: bool = true;
    /// A read without a point picks among its eligible records at random in play.
    const RANDOM_PICKS: bool = true;
```

Table 36 explains the constants.

*Table 36. The constants of the discipline of the second example.*

| Item | Value | Reason |
|---|---|---|
| `NAME` | `"plugrange"` | The `inner` name of the family |
| `USES_COUNTER` | `false` | The selection of the kind reads keys and no order of arrival. So two branches that each send to one collection can merge (KR-9). |
| `SEND_PARAMS` | The empty list | A send has no named param. The key of a record is its payload. |
| `QUERY_PARAMS` | `hi`, `k`, `lo`, `results` | The named keys of a query, in bytewise order |
| `JOIN_WINDOW` | `JoinWindow::Query` | A receive selects by a query. |
| `Window` | `Self` | The discipline gives the steps of its window itself. |
| `ENGINE_ROUTE` | `true` | The join engine runs each operation, so the kind writes no plan. |
| `RANDOM_PICKS` | `true` | A query without a point picks among its eligible records at random in play. |

*Chunk 6.8. The param rules of the discipline: `rholang/tests/reified_query_kind_plugin.rs:297-304`.*

```rust
    fn param_rule(key: &str) -> Option<ParamCheck> {
        match key {
            FLOOR_PARAM | CEILING_PARAM => Some(bound_rule),
            UNIT_PARAM => Some(unit_rule),
            PUBLISH_PARAM => Some(publish_rule),
            _ => None,
        }
    }
```

The function `param_rule` maps each key of the schema to its rule.
The registry check refuses a schema key without a rule, so the node does not start with a broken kind.

*Chunk 6.9. The three required functions on the engine route: `rholang/tests/reified_query_kind_plugin.rs:306-321`.*

```rust
    /// Fails closed. Only the head driver asks for a head, and the engine route never runs it.
    fn head<T: Serialize>(
        &self,
        _side: Side,
        _entries: &[Ordered<'_, T>],
    ) -> Result<Option<usize>, SpaceError> {
        Err(SpaceError::Inconsistent(NO_HEAD_ORDER))
    }

    /// Every entry can meet an incoming element. Only the head driver asks.
    fn reaches_head(&self, _side: Side, _queued: usize) -> bool { true }

    /// Fails closed, as `head` does.
    fn precedes(&self, _side: Side, _ord: i64, _head: i64) -> Result<bool, SpaceError> {
        Err(SpaceError::Inconsistent(NO_HEAD_ORDER))
    }
```

The trait `Discipline` requires the three head functions from each discipline.
The head driver calls them, and the join engine calls them only for the windows `Head` and `Lanes`.
A kind with the window `Query` on the engine route reaches neither of these callers.
So the functions `head` and `precedes` fail closed with `Inconsistent`.
A wrong route then fails the deploy, and it does not select a record by an order that the kind does not have.

### 6.5 The query window

#### 6.5.1 The trait

**Intuition.** The join engine holds the complete plan of a query-selected collection.
The plan has blanks, and each blank is one question about the data of the kind.
What is the key of this record?
Which records does this query accept, and in which order?
The trait `QueryWindow` is the list of these questions (`rholang/src/rust/interpreter/spaces/disciplines/query.rs:128-268`).

**The types.** The trait has 4 associated types.
The engine holds values of these types, and it reads no field of them.

*Table 37. The associated types of the trait `QueryWindow`.*

| Type | Bound | Meaning | Type of the proof kind |
|---|---|---|---|
| `Config` | `Clone` | The params of a space of the window | `RangeConfig` |
| `Key` | `Clone + Send + Sync + 'static` | The key of a record, by which a query selects it | `i64` |
| `Query` | None | A checked query of a receive | `RangeQuery` |
| `Rank` | None | The rank of an eligible record under a query | `u64` |

**The steps.** The trait has 14 steps.
12 steps have no default body, so each kind writes them.
2 steps have a default body.
Table 38 lists each step with the engine function that calls it.
Each engine function is a function of `rholang/src/rust/interpreter/spaces/join.rs`.

*Table 38. The steps of the trait `QueryWindow`.*

| Step | Default | Question | Engine function that calls it |
|---|---|---|---|
| `config(config)` | None | What are the params of this space? | `Engine::new` for each operation, and `own_datum` for the record of a send |
| `record(cfg, params, data)` | None | What is the record of this send, and what is its key? | `own_datum` |
| `record_key(record, cfg)` | None | What is the key of this stored record? | `offer`, `cascade_side` |
| `record_ord(record)` | None | What is the order of this stored record? | `record_slots` |
| `payload(record)` | None | What is the payload of this stored record? | `payload_of` and `list_retires`, and the shared functions `list_pairs` and `retire_list_members` |
| `is_list_query(query)` | None | Is this query a list-mode query? | `validate`, for each bind of a join |
| `policy_of_query(query)` | Yes | Which policy does a parked waiter keep for this query? | `consume_waiter`, `join_waiter` |
| `policy_query(cfg, policy)` | None | What is the checked query of this policy? | `join_waiter`, `list_waiter`, `query_bind`, `query_flight_bind` |
| `mode(query)` | None | Is the query in single mode or in list mode? | `list_waiter`, `query_bind`, `query_flight_bind` |
| `eligible(view, cfg, query, channel, flight, order)` | None | Which records are eligible, in selection order? | `query_bind` |
| `flight_eligibility(query, flight)` | None | Is the element in flight eligible, and with which rank? | `query_flight_bind` |
| `single_data(query, payload, rank)` | None | Which data does a single-mode bind see? | `query_bind`, `query_flight_bind` |
| `list_selection(view, cfg, query, k, pattern, channel, flight)` | None | Which list does a list-mode bind take? | `receive_list`, `commit_receive`, `list_failures`, `list_cascade_fire` |
| `list_offer(view, cfg, query, k, pattern, channel, flight)` | Yes | Which list does the element in flight complete for a list waiter? | `offer_list`, `list_failures` |

**How the engine uses the steps.** The search of a single-mode bind shows the pattern.
The outline below is the function `query_bind` (`rholang/src/rust/interpreter/spaces/join.rs:3444-3527`).
In the outline, `W` is the window of the discipline, and `cfg` is the result of `W::config`.

```text
QUERY-BIND(view, policy, pattern, order):                 ▷ one bind of a waiter in single mode
    q ← W::policy_query(cfg, policy)                      ▷ the error of a refused value
    if q is None:
        entries ← each stored record, in the order `order`
    else:
        require W::mode(q) is Single                      ▷ Inconsistent
        entries ← W::eligible(view, cfg, q, channel, no element in flight, order)
    for each (record, rank) of entries, in order:
        skip a record that another bind of the same join claims
        data ← the payload of the record, or W::single_data(q, payload, rank) with a query
        if the pattern binds data: return the record      ▷ the matcher of the host
    return None                                           ▷ the search finds no record
```

The kind answers the questions, and the engine does each other task.
The engine locks the channels, calls the matcher of the host, and stages the fire or the park.
It also fires the parked waiters that a change of the collection makes ready, which is the [cascade](glossary.md#cascade).

**Why this form.** The engine names no kind ([decision 126](decision-register.md#decision-126)).
So the kind gives its config, its key, its query and its rank as types, and the engine holds them as opaque values.
A kind must write each step without a default body.
A build of a kind that forgets a step fails, so no window is half complete.

#### 6.5.2 The query type

*Chunk 6.10. The checked query: `rholang/tests/reified_query_kind_plugin.rs:370-437`.*

```rust
/// Added by decision 138 (proof kind): a checked query of a receive. It selects the records with
/// a key in `lo..=hi`. A query with a point ranks them by the distance of the key to the point.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RangeQuery {
    /// The least key that the query selects.
    lo: i64,
    /// The greatest key that the query selects.
    hi: i64,
    /// The point of the query, or `None` for a query that ranks no record.
    near: Option<i64>,
    /// Single mode, or list mode with the length of the list.
    mode: Mode,
}

impl RangeQuery {
    /// The checked query of the policy map `map`, which holds the named params and the point
    /// under `q`. A missing bound is the bound of the space. An empty range selects no record.
    fn of(cfg: &RangeConfig, map: &BTreeMap<String, Par>) -> Result<RangeQuery, SpaceError> {
        let integer_at = |key: &str| match map.get(key) {
            None => Ok(None),
            Some(value) => match integer_of(value) {
                Some(integer) => Ok(Some(integer)),
                None => Err(SpaceError::InvalidParam {
                    key: key.to_string(),
                }),
            },
        };
        let lo = integer_at(LO_KEY)?.unwrap_or(cfg.floor);
        let hi = integer_at(HI_KEY)?.unwrap_or(cfg.ceiling);
        let near = integer_at(POSITIONAL_QUERY_KEY)?;
        let mode = match (map.get(K_KEY), map.get(RESULTS_KEY)) {
            (None, None) => Mode::Single,
            (Some(length), None) => match integer_of(length).map(usize::try_from) {
                Some(Ok(length)) if length >= 1 => Mode::List(Some(length)),
                _ => {
                    return Err(SpaceError::InvalidParam {
                        key: K_KEY.to_string(),
                    })
                }
            },
            (None, Some(results)) => match text_of(results) {
                Some(RESULTS_ALL) => Mode::List(None),
                _ => {
                    return Err(SpaceError::InvalidParam {
                        key: RESULTS_KEY.to_string(),
                    })
                }
            },
            (Some(_), Some(_)) => {
                return Err(SpaceError::InvalidParam {
                    key: RESULTS_KEY.to_string(),
                })
            }
        };
        Ok(RangeQuery { lo, hi, near, mode })
    }

    /// The eligibility of a record with the key `key`: `None` when the query does not select it,
    /// and otherwise its rank. The rank is `None` for a query without a point.
    fn admits(&self, key: Option<i64>) -> Option<Option<u64>> {
        match key {
            Some(key) if (self.lo..=self.hi).contains(&key) => {
                Some(self.near.map(|near| key.abs_diff(near)))
            }
            Some(_) | None => None,
        }
    }
}
```

A `RangeQuery` is the checked form of the query of a receive.
The function `RangeQuery::of` builds it from the policy map of a waiter.
The map holds the named params of the query, and the point under the key `q`.
Table 39 lists the checks of the function.

*Table 39. The checks of a query of a range space.*

| Part of the query | Accepted value | Error of another value |
|---|---|---|
| `lo`, `hi` | One integer. A missing bound is the bound of the space. | `InvalidParam` of the key |
| The point | One integer, or no point | `InvalidParam` of the key `q` |
| `k` | One integer of at least 1 | `InvalidParam` of the key `k` |
| `results` | The text `"all"` | `InvalidParam` of the key `results` |
| `k` together with `results` | Never | `InvalidParam` of the key `results` |

The function `admits` is the membership test of $`\mathrm{El}(q, R)`$ with the rank of the model.
Its result has two levels of `Option`.
The outer level tells whether the query selects the record.
The inner level is the rank, which is `None` for a query without a point.

#### 6.5.3 The types and the config step

*Chunk 6.11. The types of the window: `rholang/tests/reified_query_kind_plugin.rs:439-447`.*

```rust
/// Added by decision 138 (proof kind): the steps of the query window of the kind. The join
/// engine calls them for each operation, because the kind takes the engine route. Changed by
/// decision 148: the kind writes 12 steps. The steps `policy_of_query` and `list_offer` take the
/// default bodies of the trait.
impl QueryWindow for PlugRange {
    type Config = RangeConfig;
    type Key = i64;
    type Query = RangeQuery;
    type Rank = u64;
```

*Chunk 6.12. The step `config`: `rholang/tests/reified_query_kind_plugin.rs:449-451`.*

```rust
    fn config(config: &SpaceConfig) -> Result<RangeConfig, SpaceError> {
        RangeConfig::of(&config.params)
    }
```

The engine calls the step `config` at the start of each operation, before it stages a host operation.
For a send, the engine calls the step one more time when it builds the record.
A space with malformed params then fails each operation closed.

#### 6.5.4 The record steps

*Chunk 6.13. The steps `record`, `record_key`, `record_ord` and `payload`: `rholang/tests/reified_query_kind_plugin.rs:453-474`.*

```rust
    /// The record of a send: the datum envelope with the order 0 around the data. The kind has
    /// no send param, and the key is the payload itself.
    fn record(
        cfg: &RangeConfig,
        _params: &BTreeMap<String, Par>,
        data: &ListParWithRandom,
    ) -> Result<(ListParWithRandom, Option<i64>), SpaceError> {
        Ok((wrap_datum(0, data), cfg.key_of(data)))
    }

    fn record_key(
        record: &ListParWithRandom,
        cfg: &RangeConfig,
    ) -> Result<Option<i64>, SpaceError> {
        Ok(cfg.key_of(&unwrap_datum(record)?.datum))
    }

    fn record_ord(record: &ListParWithRandom) -> Result<i64, SpaceError> { Ok(datum_ord(record)?) }

    fn payload(record: &ListParWithRandom) -> Result<ListParWithRandom, SpaceError> {
        Ok(unwrap_datum(record)?.datum)
    }
```

The step `record` builds the record of a send, and it returns the key of the record with it.
The kind uses the record envelope of the built-in collections, which the function `wrap_datum` writes.
The order of each record is 0, because the kind uses no counter.

The three other steps read a stored record.
The join engine reads the order, the payload and the key of a record only through these steps.
So the join engine names no envelope of a kind.
The kind still keeps the plain envelope, because other shared code reads a record with the plain decoder (section 10.1).
So the kind computes the key of a record from its payload.

#### 6.5.5 The query steps and the value check

*Chunk 6.14. The steps `is_list_query`, `policy_query` and `mode`: `rholang/tests/reified_query_kind_plugin.rs:476-493`.*

```rust
    fn is_list_query(query: &QueryParams) -> bool {
        query.named.contains_key(K_KEY) || query.named.contains_key(RESULTS_KEY)
    }

    fn policy_query(
        cfg: &RangeConfig,
        policy: &WaiterPolicy,
    ) -> Result<Option<RangeQuery>, SpaceError> {
        match policy {
            WaiterPolicy::None => Ok(None),
            WaiterPolicy::Query(map) => RangeQuery::of(cfg, map).map(Some),
            WaiterPolicy::Level(_) => Err(SpaceError::Inconsistent(
                "a waiter of a range collection has a priority level",
            )),
        }
    }

    fn mode(query: &RangeQuery) -> Mode { query.mode }
```

A waiter that parks keeps its query as a [waiter](glossary.md#waiter) policy.
Two steps move a query into a policy and out of it.

**The default of `policy_of_query`.** The step turns the query of a receive into the policy of its waiter.
The default keeps the map of the named params, and it adds the first positional value under the key `q`.
A receive without a query, or with an empty query, gets no policy.

A kind replaces the default when its policy needs another format.
An example is a query with more than one positional value, because the default keeps only the first one.
The proof kind takes the default.

**The step `policy_query`.** The step turns a policy into a checked query.
The engine calls the step for the query of each bind before a waiter parks.
The function `join_waiter` calls it for each bind of a join (`rholang/src/rust/interpreter/spaces/join.rs:2823-2900`).
The function `receive` calls it through `list_waiter` for a waiter with one bind (`rholang/src/rust/interpreter/spaces/join.rs:3569-3583`).
So the step is the value check of a query, and a refused value fails the operation before the engine stages the waiter.

This order protects the collections of a join.
Without this early call, the search reads the query of a position only when the search reaches that position.
So a join with a bad query value can park, and each later send on its collections then fails.
The test `a_join_with_a_refused_query_value_parks_no_waiter` checks the order.

**The step `is_list_query`.** The checks of a join call this step for each bind.
A list-mode bind in a join fails with `ListModeInJoin`, because a list-mode receive has one bind.
The step reads the raw query, because the checks run before the engine builds a policy.

#### 6.5.6 The selection

*Chunk 6.15. The step `eligible`: `rholang/tests/reified_query_kind_plugin.rs:495-546`.*

```rust
    /// The eligible records of `query` in selection order (rule K2). The base order is the
    /// canonical order or the pick order, with the element in flight at the index after the
    /// stored records. A query with a point sorts by the distance, and its ties keep the base
    /// order. A query without a point keeps the base order.
    fn eligible<V: StoreView>(
        view: &mut V,
        cfg: &RangeConfig,
        query: &RangeQuery,
        channel: &Par,
        flight: Option<&Flight<'_, i64>>,
        order: EligibleOrder<'_>,
    ) -> Result<Vec<Eligible<u64>>, SpaceError> {
        let order = match (flight, order) {
            (None, EligibleOrder::Canonical) => view.canonical_data_order(channel)?,
            (None, EligibleOrder::Pick(source)) => view.pick_data_order(channel, source)?,
            (Some(flight), order) => {
                let extra = Datum {
                    a: flight.record.clone(),
                    persist: flight.persist,
                    source: flight.source.clone(),
                    size: data_size(flight.record),
                };
                match order {
                    EligibleOrder::Canonical => {
                        canonical_data_order_with(view.data_on(channel)?, &extra)
                    }
                    EligibleOrder::Pick(source) => {
                        view.pick_data_order_with(channel, &extra, source)?
                    }
                }
            }
        };
        let records = view.data_on(channel)?;
        let stored = records.len();
        let mut entries = Vec::<Eligible<u64>>::with_capacity(order.len());
        for index in order {
            let (index, key) = match (flight, index == stored) {
                (Some(flight), true) => (None, flight.key.copied()),
                _ => {
                    let record = records.get(index).ok_or(SpaceError::Inconsistent(
                        "an order index is outside the records",
                    ))?;
                    (Some(index), Self::record_key(&record.a, cfg)?)
                }
            };
            if let Some(rank) = query.admits(key) {
                entries.push(Eligible { index, rank });
            }
        }
        entries.sort_by_key(|entry| entry.rank);
        Ok(entries)
    }
```

The step computes the selection order $`\prec_{q}`$ of the model in three parts.

⟨The base order⟩.
The step takes the base order $`\beta`$ from the staged view, with the argument `order` of the engine.
The value `EligibleOrder::Pick` asks for the pick order of the operation.
The value `EligibleOrder::Canonical` asks for the canonical order.
With an element in flight, the order holds one more index, which is the number of the stored records.

⟨The filter⟩.
The loop reads the key of each element and keeps the elements that the query admits.
An entry of the result holds the index of a stored record, or `None` for the element in flight.

⟨The rank order⟩.
The function `sort_by_key` is a stable sort.
So two entries with one rank keep their base order, as the model requires.

This step is where rule KR-2 binds a query kind.
The step calls no random generator, and it reads no order of a hash map.
Each tie goes back to the base order, and the base order comes from a pick helper of the host.
In play, the helper shuffles the canonical order one time.
In rigged replay, the helper puts the recorded record first, so replay selects the record of play.

*Chunk 6.16. The steps `flight_eligibility` and `single_data`: `rholang/tests/reified_query_kind_plugin.rs:548-562`.*

```rust
    fn flight_eligibility(
        query: &RangeQuery,
        flight: &Flight<'_, i64>,
    ) -> Result<Option<Option<u64>>, SpaceError> {
        Ok(query.admits(flight.key.copied()))
    }

    /// A single-mode bind binds the payload of its record as the program sent it.
    fn single_data(
        _query: &RangeQuery,
        payload: &ListParWithRandom,
        _rank: Option<&u64>,
    ) -> Result<ListParWithRandom, SpaceError> {
        Ok(payload.clone())
    }
```

The step `flight_eligibility` answers for one element in flight without a read of the store.
The engine calls it when a send meets a parked waiter in single mode.
The step `single_data` gives the data that the pattern of a single-mode bind sees.
The proof kind delivers the payload as the program sent it.
A kind can add the rank to the data there, as VectorDB adds its score on request.

#### 6.5.7 The list

*Chunk 6.17. The step `list_selection`: `rholang/tests/reified_query_kind_plugin.rs:564-612`.*

```rust
    /// The list of the first `min(k, n)` eligible records in canonical selection order, as one
    /// list value that `pattern` binds. An empty list and a list that the pattern refuses give
    /// `None`. A member is `None` at the place of the element in flight. Changed by decision 148:
    /// the shared `list_data` builds the list value, and the kind adds nothing to a value.
    fn list_selection<V: StoreView>(
        view: &mut V,
        cfg: &RangeConfig,
        query: &RangeQuery,
        k: Option<usize>,
        pattern: &BindPattern,
        channel: &Par,
        flight: Option<&Flight<'_, i64>>,
    ) -> Result<Option<ListFire>, SpaceError> {
        let entries = Self::eligible(view, cfg, query, channel, flight, EligibleOrder::Canonical)?;
        let length = k.map_or(entries.len(), |k| k.min(entries.len()));
        let records = view.data_on(channel)?;
        let mut members = Vec::<Option<(ParDatum, usize)>>::with_capacity(length);
        let mut payloads = Vec::<ListParWithRandom>::with_capacity(length);
        for entry in entries.iter().take(length) {
            match (entry.index, flight) {
                (Some(index), _) => {
                    let record = records
                        .get(index)
                        .ok_or(SpaceError::Inconsistent(
                            "a list index is outside the records",
                        ))?
                        .clone();
                    payloads.push(Self::payload(&record.a)?);
                    members.push(Some((record, index)));
                }
                (None, Some(flight)) => {
                    payloads.push(flight.payload.clone());
                    members.push(None);
                }
                (None, None) => {
                    return Err(SpaceError::Inconsistent(
                        "a list holds an element in flight, but none is in flight",
                    ))
                }
            }
        }
        match payloads.is_empty() {
            true => Ok(None),
            false => {
                let data = list_data(&payloads, |payload| payload, |_, value| Ok(value))?;
                Ok(view
                    .bind(pattern, &data)
                    .map(|matched| ListFire { matched, members }))
            }
        }
    }
}
```

A list-mode bind binds one value, which is the list of its members.
The step takes the first $`\min(k, n)`$ entries of the selection in canonical base order.
A list keeps the canonical order, so its members are the same in play and in replay with no pick.

The shared function `list_data` builds the one value from the payloads of the members.
The two closures of the call give the payload of a member and the value of a member.
The proof kind adds nothing to a value.
The step then asks the staged view to bind the pattern, and it returns the bound values with the members.
A member is `None` at the place of the element in flight.

The step returns `None` for an empty list and for a list that the pattern refuses.
The engine then parks the waiter.

**The default of `list_offer`.** The step answers for a send that meets a parked list waiter.
It gives the list that the element in flight completes, or `None`.

The default calls `list_selection` with the element in flight, and it keeps the list only when the element is a member.
The contract of the step fixes its result.
So a kind replaces the default only to compute the same list in another way.
The proof kind and VectorDB both take the default.

After a list fires, four shared functions test and retire the members of the list.
The kind writes no code for them.
The test `a_list_query_retires_its_members` shows the result: a list of 2 takes its records in 2 COMM events on its data channel.

### 6.6 The check of the values

*Chunk 6.18. The function `check_values`: `rholang/tests/reified_query_kind_plugin.rs:323-340`.*

```rust
    /// Checks the shape of the query of a receive before any staging: a query takes at most one
    /// point. Changed by decision 148: the engine reads the values of each query before a waiter
    /// parks (`QueryWindow::policy_query`). The default policy keeps only the first positional
    /// value, so the kind checks the count here. The function writes no plan.
    fn check_values(
        &self,
        _config: &SpaceConfig,
        _params: &BTreeMap<String, Par>,
        query: Option<&QueryParams>,
    ) -> Result<(), SpaceError> {
        let Some(query) = query else {
            return Ok(());
        };
        match query.payload.as_slice() {
            [] | [_] => Ok(()),
            _ => Err(SpaceError::PositionalParamsUnsupported),
        }
    }
```

The step `policy_query` checks each value of a query, so `check_values` does not repeat that check.
The function still checks what a policy cannot show.
The default policy keeps only the first positional value.
So the function refuses a query with two points, with `PositionalParamsUnsupported`.
The function is also the place for a check of the send params, which this kind does not have.

The test `a_query_with_a_refused_value_fails_before_any_staging` checks both paths.
A point or a bound that is no integer fails with `InvalidParam` of its key.
Two points fail with `PositionalParamsUnsupported`.
No failed deploy of the test parks a waiter.

### 6.7 The creation rule and the config entries

*Chunk 6.19. The creation rule and the config entries: `rholang/tests/reified_query_kind_plugin.rs:350-366`.*

```rust
    /// The creation rule of the kind: the params make a config, so `floor` is not above
    /// `ceiling`.
    fn check_creation(
        _qualifier: SpaceQualifier,
        params: &BTreeMap<String, Par>,
    ) -> Result<(), SpaceError> {
        RangeConfig::of(params).map(|_| ())
    }

    /// The derived entry `domain` of the `config` reply: the bounds and the unit of the space.
    fn config_entries(_space: NativeSpace, config: &SpaceConfig) -> Vec<(&'static str, Par)> {
        match RangeConfig::of(&config.params) {
            Ok(cfg) => vec![(DOMAIN_ENTRY, text(&cfg.domain()))],
            Err(_) => Vec::new(),
        }
    }
}
```

**The creation rule.** A param rule sees one value, so it cannot compare `floor` with `ceiling`.
The creation rule gets each canonical param, and it builds the config.
A config that fails then fails the factory call, and no space exists.
Table 40 lists the constructors of the test `the_param_rules_and_the_creation_rule_check_a_constructor`.

*Table 40. Refused constructors of a range space.*

| Constructor params | Error | Gate that refuses |
|---|---|---|
| `ceiling=1, floor=5, unit="points"` | `InvalidParam` of `ceiling` | The creation rule |
| `ceiling="nine", floor=0, unit="points"` | `InvalidParam` of `ceiling` | The param rule of `ceiling` |
| `ceiling=9, floor=0, unit=7` | `InvalidParam` of `unit` | The param rule of `unit` |
| `ceiling=9, floor=0, publish=1, unit="points"` | `InvalidParam` of `publish` | The param rule of `publish` |
| `ceiling=9, unit="points"` | `MissingParam` of `floor` | The required params of the family |

**The config entries.** The function `config_entries` adds the entry `domain` to the `config` reply of a space.
The entry is a function of the stored params, so the config record does not store it.
The test `the_alias_creates_a_space_of_the_family_with_its_derived_config_entry` reads the reply.
For the test constructor, the entry is the text `0..=99 points`.

### 6.8 The commit capture

The kind has a capture only to show the seam.
A space with `publish = true` counts the commits that the runtime publishes.

*Chunk 6.20. The commit capture and its effect: `rholang/tests/reified_query_kind_plugin.rs:216-272`.*

```rust
/// Added by decision 138 (proof kind): the effects that the captures of the range spaces derived,
/// in play and in rigged replay. A capture derives one effect for each committed transaction.
static DERIVED_EFFECTS: AtomicUsize = AtomicUsize::new(0);

/// Added by decision 138 (proof kind): the effects that the runtime published.
static PUBLISHED_COMMITS: AtomicUsize = AtomicUsize::new(0);

/// Added by decision 138 (proof kind): the commit capture of a range space with `publish = true`
/// (`Discipline::commit_capture`). It counts the stores that its plan stages.
#[derive(Debug, Default)]
struct CommitCounter {
    /// The stores that the plan staged since its last restart.
    stores: usize,
}

impl CommitCapture for CommitCounter {
    fn store(
        &mut self,
        _index: usize,
        _channel: &Par,
        _record: &ListParWithRandom,
        _persistent: bool,
    ) {
        self.stores += 1;
    }

    fn restart(&mut self) { self.stores = 0; }

    /// The effect of each committed transaction: the number of its stores. The count of the
    /// derived effects rises in play and in rigged replay.
    fn effect(&self, _receipt: &ParSpaceReceipt) -> Option<Arc<dyn CommitEffect>> {
        DERIVED_EFFECTS.fetch_add(1, Ordering::SeqCst);
        Some(Arc::new(CountedCommit {
            stores: self.stores,
        }))
    }
}

/// Added by decision 138 (proof kind): the effect of one commit of a range space with a capture.
#[derive(Debug, PartialEq, Eq)]
struct CountedCommit {
    /// The stores that the plan of the commit staged.
    stores: usize,
}

impl CommitEffect for CountedCommit {
    /// Counts one publish. Only play publishes an effect.
    fn publish(self: Arc<Self>) { PUBLISHED_COMMITS.fetch_add(1, Ordering::SeqCst); }

    fn same(&self, other: &dyn CommitEffect) -> bool {
        let other: &dyn Any = other;
        match other.downcast_ref::<CountedCommit>() {
            Some(other) => self == other,
            None => false,
        }
    }
}
```

*Chunk 6.21. The function `commit_capture`: `rholang/tests/reified_query_kind_plugin.rs:342-348`.*

```rust
    /// The capture of a space with `publish = true`. Every other space has no capture.
    fn commit_capture(config: &SpaceConfig) -> Option<Box<dyn CommitCapture>> {
        match config.params.get(PUBLISH_PARAM).and_then(flag_of) {
            Some(true) => Some(Box::new(CommitCounter::default())),
            Some(false) | None => None,
        }
    }
```

The function `commit_capture` gives a new capture for each plan of a space with the flag.
The capture `CommitCounter` counts the stores that its plan stages, and it forgets them at a restart.
After the commit, the function `effect` gives one `CountedCommit` with the count.
The function `publish` of the effect then adds one to the static `PUBLISHED_COMMITS`.
The function `same` compares two effects through a downcast, because an outcome holds an effect as a trait object.

The two statics of the chunk are state outside the host.
No step of the window reads them, so they do not change a plan (KR-1).
A program can read the count only through a recorded process, which section 6.9 shows.

The test `a_commit_publishes_once_in_play_and_never_in_rigged_replay` runs one program with four collection operations.
Table 41 gives the three counts after each run of the test.

*Table 41. The counts of the capture test.*

| Run | Derived effects | Published commits | Calls of the service |
|---|---|---|---|
| Play on a space without a capture | 0 | 0 | 1 |
| Play on a space with a capture | 4 | 4 | 2 |
| Rigged replay of the second play | 8 | 4 | 2 |

Play derives and publishes one effect for each commit.
Rigged replay derives each effect again, publishes none, and calls no service.
So a derived index follows the commits of play, and replay never writes it a second time.

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the test replays the second play with rigged replay, and the counts stay the same. Before, the test replayed it with native replay.*

### 6.9 The processes

*Chunk 6.22. The channels and the handlers of the two processes: `rholang/tests/reified_query_kind_plugin.rs:627-688`.*

```rust
/// Added by decision 138 (proof kind): the channel of the plain process of the kind.
const RANGE_RANK: SystemChannel = SystemChannel {
    urn: "rho:plugrange:rank",
    op: 0x51,
    arity: 3,
};

/// Added by decision 138 (proof kind): the channel of the recorded process of the kind.
const RANGE_PUBLISHED: SystemChannel = SystemChannel {
    urn: "rho:plugrange:published",
    op: 0x52,
    arity: 1,
};

/// Added by decision 138 (proof kind): the calls of the handler of `rho:plugrange:rank`.
static RANK_CALLS: AtomicUsize = AtomicUsize::new(0);

/// Added by decision 138 (proof kind): the calls of the service of `rho:plugrange:published`.
static PUBLISHED_CALLS: AtomicUsize = AtomicUsize::new(0);

/// The count `count` as an integer par.
fn count_par(count: usize) -> Par { integer(i64::try_from(count).unwrap_or(i64::MAX)) }

/// Added by decision 138 (proof kind): the handler of `rho:plugrange:rank`, a plain process
/// (`KindHandler::Plain`). `rank!?(key, point)` replies the distance of `key` to `point`, the
/// rank of the window. It replies `Nil` for an argument that is no integer. The handler is
/// deterministic, so play and rigged replay both run it.
fn range_rank(
    _runtime: Arc<ReifiedRuntime>,
    args: Vec<Par>,
) -> Pin<Box<dyn Future<Output = Result<Vec<Par>, InterpreterError>> + Send>> {
    Box::pin(async move {
        RANK_CALLS.fetch_add(1, Ordering::SeqCst);
        let distance = match args.as_slice() {
            [key, point] => match (integer_of(key), integer_of(point)) {
                (Some(key), Some(point)) => {
                    integer(i64::try_from(key.abs_diff(point)).unwrap_or(i64::MAX))
                }
                _ => Par::default(),
            },
            _ => Par::default(),
        };
        Ok(vec![distance])
    })
}

/// Added by decision 138 (proof kind): the service of `rho:plugrange:published`, a recorded
/// process (`KindHandler::Recorded`). `published!?()` replies the number of published commits.
/// The number is a state of this process and not of the chain. So play records the reply, and
/// rigged replay delivers the record and never calls the service.
fn published_commits(
    _runtime: Arc<ReifiedRuntime>,
    args: Vec<Par>,
) -> Pin<Box<dyn Future<Output = Result<Vec<Par>, ServiceFailure>> + Send>> {
    Box::pin(async move {
        PUBLISHED_CALLS.fetch_add(1, Ordering::SeqCst);
        match args.as_slice() {
            [] => Ok(vec![count_par(PUBLISHED_COMMITS.load(Ordering::SeqCst))]),
            _ => Err(ServiceFailure::BadArgument),
        }
    })
}
```

**The plain process.** The call `rank!?(key, point)` replies the distance of `key` to `point`.
The channel has the arity 3: the reply channel and two arguments.
The handler is a function of its arguments alone, so it has the form `KindHandler::Plain`.
Play and rigged replay both run it.
The test `the_plain_process_runs_in_play_and_in_rigged_replay` counts 2 calls for one deploy of a session.

**The recorded process.** The call `published!?()` replies the number of the published commits.
The channel has the arity 1, because the reply channel is its only argument.
The number is state of the node process and not of the chain.
Two validators can hold different numbers, so the process must be a recorded process (KR-5).
Play records the reply, and rigged replay delivers the record and never calls the service.

The statics `RANK_CALLS` and `PUBLISHED_CALLS` count the calls for the tests.
They are test instruments, and a kind for production holds no such counter.

### 6.10 The registration

*Chunk 6.23. The agent, the factory channel and the alias: `rholang/tests/reified_query_kind_plugin.rs:616-625`.*

```rust
/// Added by decision 138 (proof kind): the agent of the family `hashmap:plugrange`.
static HASHMAP_PLUGRANGE: GenericSpace<HashMapOuter, PlugRange> =
    GenericSpace::new(HashMapOuter, PlugRange);

/// Added by decision 138 (proof kind): the factory channel of the family. `Family::channel`
/// derives its URN from the names of the store and the discipline, so the kind writes no URN.
const PLUGRANGE_FACTORY: SystemChannel = Family::channel::<HashMapOuter, PlugRange>(0x50);

/// Added by decision 138 (proof kind): the alias of the factory (`Family::aliased`).
const PLUGRANGE_ALIAS: &str = "rho:space:plugrange";
```

*Chunk 6.24. The registration of the proof kind: `rholang/tests/reified_query_kind_plugin.rs:690-720`.*

```rust
/// Added by decision 138 (proof kind): the registration of the kind. It is the only link of the
/// kind to the shared code: one family with an alias, and two processes.
#[distributed_slice(SPACE_KINDS)]
static PLUGRANGE_KIND: SpaceKind = SpaceKind {
    families: &[Family::new(
        &HASHMAP_PLUGRANGE,
        PLUGRANGE_FACTORY,
        &[CEILING_PARAM, FLOOR_PARAM, PUBLISH_PARAM, UNIT_PARAM],
        &[CEILING_PARAM, FLOOR_PARAM, UNIT_PARAM],
    )
    .aliased(&[PLUGRANGE_ALIAS])],
    processes: &[
        SpaceProcess {
            channel: RANGE_RANK,
            handler: KindHandler::Plain(range_rank),
        },
        SpaceProcess {
            channel: RANGE_PUBLISHED,
            handler: KindHandler::Recorded(published_commits),
        },
    ],
    services: None,
};

/// The family of the proof kind, as the registry holds it.
fn range_family() -> &'static Family {
    PLUGRANGE_KIND
        .families
        .first()
        .expect("the proof kind registers one family")
}
```

The kind registers one family on the built-in HashMap store.
The function `Family::channel` gives the factory the URN `rho:space:hashmap:plugrange`, and the kind writes no URN literal.
The schema list holds the four params in bytewise order, and the required list holds three of them.
The alias `rho:space:plugrange` is a second URN of the factory.
The kind has no external service, so the field `services` is `None`.

This static is the only link of the kind to the shared code.

### 6.11 The row of the kind kit

*Chunk 6.25. The row of the proof kind and the call of the kind kit: `rholang/tests/reified_query_kind_plugin.rs:724-778`.*

```rust
/// Added by decision 138 (proof kind): the block parts of the kind. Block 1 leaves two records
/// on `a` and a parked query on `b`. Block 2 takes the record nearest to 2 and fires the parked
/// query. Block 3 joins `d` with the record of `a` nearest to 2.
const RANGE_BLOCKS: BlockParts = BlockParts {
    state: r#"a!(1) | a!(2) | for (@w <- b ~ (; lo=3, hi=9)) { out!(["fired", w]) }"#,
    touch: r#"for (@x <- a ~ (2)) { out!(["take", x]) | a!(x + 10) } | b!(3)"#,
    join: r#"for (@p <- d & @q <- a ~ (2)) { out!(["join", p, q]) } | d!(5)"#,
};

/// Added by decision 138 (proof kind): the row of the proof discipline for the kind kit, over a
/// space of the domain `0..=99`. Its part holds each query shape of one collection. The shapes
/// are a point, a peek, a range, a point with a range over a persistent record, and a list of
/// all records. Each bind of its join has a query of its own. Two takes leave one of the three
/// records of `a`, so the take of the warm and cold check finds a record in each interleaving.
const PLUGRANGE_DISCIPLINE: DisciplineProfile = DisciplineProfile {
    name: PlugRange::NAME,
    params: r#"ceiling=99, floor=0, unit="points""#,
    part: Part {
        source: r#"a!(3) | a!(5) | a!(8) | b!!(4) |
for (@x <- a ~ (5)) { out!(["take", x]) } |
for (@y <<- a) { out!(["peek", y]) } |
for (@z <- a ~ (; lo=0, hi=9)) { out!(["range", z]) } |
for (@w <- b ~ (4; lo=4, hi=4)) { out!(["persistent", w]) } |
for (@all <- b ~ (; results="all")) { out!(["all", all]) }"#,
        certain: &["take", "peek", "range", "persistent", "all"],
        optional: &[],
    },
    join: Part {
        source: r#"for (@p <- c ~ (5) & @q <- d ~ (; lo=0, hi=9)) { out!(["join", p, q]) } |
c!(5) | d!(6)"#,
        certain: &["join"],
        optional: &[],
    },
    again: r#"for (@x <- a) { out!(["again", x]) | a!(x + 10) }"#,
    state: RANGE_BLOCKS.state,
    touch: RANGE_BLOCKS.touch,
    blocks: RANGE_BLOCKS,
    values: ["4", "7"],
    query: " ~ (; lo=0, hi=9)",
    ordered: PlugRange::USES_COUNTER,
};

/// Added by decision 138 (proof kind): the built-in rows with the two discipline rows of this
/// binary. The store of both families is the built-in `hashmap` store, so no store row is new.
fn range_profiles() -> Profiles {
    Profiles::built_in().with(&[], &[&PLUGRANGE_DISCIPLINE, &NO_WINDOW_DISCIPLINE])
}

/// Added by decision 138 (proof kind): the kind kit over the family of the proof kind. The kind
/// gives one discipline row and gets each cross-cutting check with one line (`kind_kit::run`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_proof_kind_passes_the_kind_kit() {
    let families: Vec<&'static Family> = PLUGRANGE_KIND.families.iter().collect();
    kind_kit::run(&range_profiles(), &families).await;
}
```

The kind brings no store, so it gives the kit one discipline row and no store row.
The row holds Rholang texts that use each query shape of the kind.
The field `query` is the query that the kit adds to the receives of its own programs.
The field `ordered` reads `USES_COUNTER`, which is false.
So the kit checks that two branches with writes on one collection merge without a conflict.

The function `range_profiles` also adds the row of the discipline `PlugNoWindow` of scenario 7.
The registry check of the kit wants a row for each [registered family](glossary.md#registered-family) of the binary.
Section 8 describes the fields of a row and the six checks.

### 6.12 The scenarios and the list of the chunks

The tests after the declaration run seven scenarios.
Table 42 lists them.
Two more tests at the end of the file check fail-closed rules of a kind process ([decision 152](decision-register.md#decision-152)).

*Table 42. The scenarios of the second example.*

| Scenario | What it proves | Tests |
|---|---|---|
| 1. A single-mode query | The selection of the model, alone and beside a waiting join. A record without a key and a refused value. | `a_single_query_takes_the_nearest_record_of_its_range`, `a_single_query_selects_the_same_records_beside_a_waiting_join`, `a_query_selects_no_record_without_a_key`, `a_query_with_a_refused_value_fails_before_any_staging`, `a_join_with_a_refused_query_value_parks_no_waiter` |
| 2. A list-mode query | A list retires its members. A send and a take each fire a parked list waiter. | `a_list_query_retires_its_members`, `a_send_that_completes_the_list_fires_a_parked_list_query`, `a_take_that_changes_the_list_fires_a_parked_list_query` |
| 3. A parked query | A waiter keeps the policy of its query, and a later send fires it. | `a_parked_query_keeps_its_policy_and_a_later_send_fires_it` |
| 4. Joins | A join takes a query bind. The engine refuses a list bind in a join. A join binds over the stored state of an earlier block. | `a_join_takes_one_query_bind`, `a_list_bind_in_a_join_is_refused`, `the_block_join_binds_a_query_over_the_stored_state` |
| 5. Play against rigged replay | Replay meets each event of the log of play, and it gives the cost and the post-state root of play. | `play_and_rigged_replay_give_equal_rows` |
| 6. The commit capture | One publish for each commit in play, and none in rigged replay | `a_commit_publishes_once_in_play_and_never_in_rigged_replay` |
| 7. A window without steps | A discipline with the window `Query` and `NoQueryWindow` fails each operation closed. | `a_query_window_without_steps_fails_closed` |

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): scenarios 5 and 6 replay with rigged replay. Before, they replayed with native replay, and scenario 5 met each row of play.*

Scenario 7 uses a second discipline, `PlugNoWindow`.
It selects the window `Query` and gives `NoQueryWindow` as its window.
The build accepts it.
Each send, receive and join then fails with `Inconsistent`, and the space stores no record and parks no waiter.

Table 43 lists the chunks of this section in the order of the file.
The chunks hold each code line of the declaration, from line 84 to line 721.
A line of the declaration outside the chunks is blank or a comment line.

*Table 43. The chunks of the second example in file order.*

| Lines | Chunk | Content |
|---|---|---|
| 40 to 82 | 6.2 | The imports |
| 92 to 116 | 6.3 | The names of the params and of the query keys |
| 118 to 153 | 6.4 | The writers and the readers of a par |
| 155 to 163 | 6.5 | The param rules |
| 165 to 213 | 6.6 | The typed config |
| 215 to 271 | 6.20 | The commit capture and its effect |
| 273 to 294 | 6.7 | The discipline and its constants |
| 296 to 303 | 6.8 | The function `param_rule` |
| 305 to 320 | 6.9 | The three required functions |
| 322 to 339 | 6.18 | The function `check_values` |
| 341 to 347 | 6.21 | The function `commit_capture` |
| 349 to 365 | 6.19 | The creation rule and the config entries |
| 369 to 436 | 6.10 | The checked query |
| 438 to 446 | 6.11 | The types of the window |
| 448 to 450 | 6.12 | The step `config` |
| 452 to 473 | 6.13 | The record steps |
| 475 to 492 | 6.14 | The query steps |
| 494 to 544 | 6.15 | The step `eligible` |
| 546 to 560 | 6.16 | The steps `flight_eligibility` and `single_data` |
| 562 to 613 | 6.17 | The step `list_selection` |
| 617 to 626 | 6.23 | The agent, the factory channel and the alias |
| 628 to 689 | 6.22 | The processes |
| 691 to 721 | 6.24 | The registration |
| 725 to 779 | 6.25 | The row of the kind kit and its call |
| 929 to 951 | 6.1 | The single-mode queries of scenario 1 |

The closing brace of the block `impl QueryWindow` is the last line of chunk 6.17.
The closing brace of the block `impl Discipline` is the last line of chunk 6.19.

## 7. Rules KR-1 to KR-9

A kind obeys nine rules.
Section 2.4 derives each rule from the storage rule.
This section states each rule, gives its reason, and names the tests that check it.
The [specification, section 12.6](specification.md#126-the-rules-for-a-space-kind) holds the normative text of each rule.
Table 44 lists the rules.

*Table 44. The rules for a space kind.*

| Rule | Short form | Derived in | First check |
|---|---|---|---|
| [KR-1](#kr-1-keep-all-state-in-host-records) | Keep all state in host records. | Section 2.4.1 | `kind_kit::check_checkpoint_reset` |
| [KR-2](#kr-2-make-each-plan-a-deterministic-function) | Make each plan a deterministic function. | Section 2.4.2 | `kind_kit::check_play_replay` |
| [KR-3](#kr-3-lock-every-channel-that-a-plan-reads-or-writes) | Lock every channel that a plan reads or writes. | Section 3.2 | The error `UnlockedChannel` of the host |
| [KR-4](#kr-4-meter-as-a-host-operation-and-bound-the-work) | Meter as a host operation, and bound the work. | Section 2.4.4 | `kind_kit::check_cost` |
| [KR-5](#kr-5-record-the-answer-of-a-non-deterministic-service) | Record the answer of a non-deterministic service. | Section 2.4.2 | The proof kind, scenario 6 |
| [KR-6](#kr-6-add-no-protobuf-field) | Add no protobuf field. | Section 2.4.5 | Two state root tests of `casper` |
| [KR-7](#kr-7-ship-a-kind-as-consensus-code) | Ship a kind as consensus code. | Section 2.4.5 | No test |
| [KR-8](#kr-8-keep-each-op-byte-and-each-name-stable) | Keep each op byte and each name stable. | Section 2.4.5 | `kind_kit::check_registry` |
| [KR-9](#kr-9-state-the-merge-rule-with-the-counter) | State the merge rule with the counter. | Section 2.4.3 | `kind_kit::check_merge` |

A test can show that a kind breaks a rule.
A test cannot show that a kind obeys a rule in each case, when the rule says what a plan never does.
Rules KR-1, KR-2 and KR-5 have this form.
For such a rule, the section also names the review that protects the rule.

### KR-1: Keep all state in host records

**Statement.** A kind keeps all state of a space in host records on the [storage channels](glossary.md#storage-channel) of the space ([specification, rule KR-1](specification.md#rule-kr-1)).

**Reason.** The checkpoint saves the host records, and the state root covers them (section 2.4.1).
A reset and a restart restore the host records and nothing else.
So a value in a static, in a file or in a service is in no state root.
Two validators with one state root can then stage two different plans.

A derived index is not state of a space when no plan reads it.
The [commit capture](glossary.md#commit-capture) feeds such an index after a commit, in play only (section 3.6).

**Check.** Three checks of the kind kit show the result of the rule.
Table 45 lists them.

*Table 45. The checks of rule KR-1.*

| Check of `rholang/tests/support/kind_kit.rs` | What the check shows |
|---|---|
| `check_checkpoint_reset` | A reset and a restart restore the stored state of a family. The next block then has one outcome and one cost. |
| `check_cost`, through `check_warm_cold` | The runtime that created a space and a restarted runtime give one outcome and one cost. |
| `check_qualifiers`, through `check_sweep` | A `temp` space leaves no space channel, and a `default` space leaves its records on durable channels. |

The first check runs only for a profile with a stored family (section 8.5).
The three checks show the visible result of the rule.
They cannot show that a kind has no other state.
So the review of a kind reads each plan step and looks for a static, a file or a service call.

### KR-2: Make each plan a deterministic function

**Statement.** A plan is a deterministic function of the staged view, the operation and the picks of the host ([specification, rule KR-2](specification.md#rule-kr-2)).
A kind draws a random pick only through the pick helpers of the host.
These helpers are `Cx::pick_data_order` and the order `EligibleOrder::Pick` of the query window.

**Reason.** Each validator computes the plan again in replay (section 2.4.2).
Rigged replay accepts a staged operation only when the operation follows its recorded row in the rigged log.
So a plan that differs on a second node makes a valid block fail.
The pick helpers give the one random choice that replay can repeat.
Play shuffles the candidates, and replay puts the record of the recorded COMM first (`rholang/src/rust/interpreter/spaces/disciplines/query.rs:91-99`).

**Check.** Two tests check the rule for a kind.

- The kit check `check_play_replay` plays the program of a family. Rigged replay must then reproduce the play.
- The test `play_and_rigged_replay_give_equal_rows` runs each query shape of the proof kind (`rholang/tests/reified_query_kind_plugin.rs:1466`). Replay gives the errors, the phlo and the state root of play.

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): rigged replay checks the plan against the rigged log. Before, native replay accepted a staged operation only when the operation met its recorded row.*

A test finds a plan that is not deterministic only when two runs differ.
So the review of a kind looks for each fourth input of the list in section 2.4.2.

### KR-3: Lock every channel that a plan reads or writes

**Statement.** A transaction holds the lock of each channel that its plan reads or writes ([specification, rule KR-3](specification.md#rule-kr-3)).
The lock keys are the keys of phase A and the keys of the scope of phase B (section 3.2).

**Reason.** A plan is correct only for the staged view that it read.
The locks keep each channel of that view unchanged until the commit.
A transaction takes each lock before its first staged operation, and it releases each lock after the commit.
Such a transaction is two-phase, and two-phase locking is the classical condition for a serializable schedule [[EGLT76](#ref-eglt76)].
So a concurrent host operation cannot change a channel between the plan and the commit.

**Check.** The host enforces the rule, and a kind writes no lock code.
The shared layers compute the lock keys of each operation (section 3.2).
The host refuses a staged operation on a channel outside the lock keys with the error `UnlockedChannel` (`rspace++/src/rspace/space_store_handle.rs:1308-1313`).
So a play of the kind kit fails when a plan leaves the lock keys.
Table 46 lists the tests of the shared code.

*Table 46. The tests of rule KR-3.*

| Test | Location | What the test checks |
|---|---|---|
| `space_store_handle_uncovered_channel_fails_closed` | `rspace++/tests/reified_space_store_handle.rs:2639` | A staged operation on a channel without its lock fails before any access to the hot store. |
| `space_store_handle_lock_coverage_covers_touched_channels` | `rspace++/tests/reified_space_store_handle.rs:2674` | The coverage holds each channel that a staged operation touches. |
| `space_store_handle_lock_coverage_holds_the_exact_phase_b_keys` | `rspace++/src/rspace/space_store_handle.rs:5145` | The coverage holds exactly the keys of phase B. |
| `space_queue_collection_lock_keys_cover_every_touched_channel` | `rholang/src/rust/interpreter/spaces/generic.rs:6202` | The lock keys of a keyed operation cover each channel that the operation touches. |
| `pathmap_staging_stays_in_the_lock_keys` | `rholang/tests/reified_pathmap.rs:2825` | Each channel that a PathMap job stages lies in the lock keys of its transaction. |

### <a id="kr-4-meter-through-the-accounting-observer-and-bound-the-work"></a>KR-4: Meter as a host operation and bound the work

**Statement.** A space operation meters each of its rows as a host operation of `ca-canary`, through the charges of the host ([specification, rule KR-4](specification.md#rule-kr-4)).
A kind bounds the work of one transaction.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): a space operation meters each row as a host operation. Before, the rule was "meter through the accounting observer", and a space operation metered only its COMMs and its stored bytes through the calls of the [accounting observer](glossary.md#accounting-observer).*

**Reason.** The cost of a deploy is consensus data, so replay must give the cost of play (section 2.4.4).
The host charges each row with the functions of `ChargingRSpace` and `RSpace`: the issue, the search and the result.
No trait of a kind has a cost item, so a kind cannot charge another amount.
The search charge prices the search of the host operation of a row, and no charge prices the other steps of a plan.
A plan without a bound lets one deploy use a validator with no charge.

The shared drivers bound the fires of one transaction with `FIRE_ROUND_CAP`, which is 64 (`rholang/src/rust/interpreter/reified/costs.rs:12-15`).
A plan that scans the records of a channel does work in proportion to the number of the records.
The constant `Discipline::CAPACITY` and the function `Discipline::bound` give a collection its record bound.

**Check.** The kit check `check_cost` checks the meter part of the rule (`rholang/tests/support/kind_kit.rs:757-766`).
Each play of the check certifies, so replay gives the cost of play.
Each play pays phlo and delivers an allowed set of labels.
For a family that keeps values in a durable space, the runtime that created a space and a restarted runtime give one cost.
Table 47 lists the tests of the bound of the shared drivers.

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the check has no journal to read. Before, it also checked that each COMM of the log was a journal row with a COMM record.*

*Table 47. The tests of the work bound of the shared drivers.*

| Test | Location | What the test checks |
|---|---|---|
| `fire_rounds_follow_the_a10_rule_and_the_cap` | `rholang/src/rust/interpreter/reified/costs.rs:79` | The rule that ends a fire loop |
| `space_queue_round_cap_reissues_the_rest` | `rholang/src/rust/interpreter/spaces/generic.rs:5264` | The head driver stops at the cap and re-issues the rest. |
| `space_joins_cascade_round_cap_reissues_settle` | `rholang/tests/reified_joins.rs:2033` | The join engine stops at the cap and re-issues one settle job. |

No test checks the work of a step that a kind writes itself.
The review of a kind checks that each loop of a step has a bound.

### KR-5: Record the answer of a non-deterministic service

**Statement.** A non-deterministic service answers only through a [recorded process](glossary.md#recorded-process) ([specification, rule KR-5](specification.md#rule-kr-5)).
Such a service never decides a COMM.

**Reason.** The answer of a service can differ between two nodes and between two calls.
Play records the answer in the event log, and replay delivers the record and calls no service (section 2.4.2).
So each validator computes with the answer of play.
A plan calls no service, because a service is none of the three inputs of a plan.
The effect of a commit leaves the node after the commit, in play only, and no plan reads its result (section 3.6).

**Check.** Table 48 lists the tests.

*Table 48. The tests of rule KR-5.*

| Test | Location | What the test checks |
|---|---|---|
| `a_commit_publishes_once_in_play_and_never_in_rigged_replay` | `rholang/tests/reified_query_kind_plugin.rs:1532` | Play publishes one effect for each commit. Rigged replay publishes none, delivers the recorded reply, and never calls the service. |
| `a_kind_registered_in_a_test_plugs_into_the_registry` | `rholang/tests/reified_kind_plugin.rs:206` | A process with the handler `KindHandler::Recorded` is a recorded process of the host. |
| `a_kind_registered_in_a_test_runs_its_spaces` | `rholang/tests/reified_kind_plugin.rs:394` | The recorded process gives its reply in play, and rigged replay certifies the deploy. |
| `the_plain_process_runs_in_play_and_in_rigged_replay` | `rholang/tests/reified_query_kind_plugin.rs:907` | A deterministic handler runs in play and in rigged replay. |
| `a_recorded_process_replies_and_replays_a_failure` | `rholang/tests/reified_query_kind_plugin.rs:1800` | Play records the reply and the two failure replies of a recorded service. Rigged replay delivers them and never calls the service. |

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the tests replay with rigged replay. Before, they replayed with native replay.*

The type of a service also protects the rule.
A `RecordedService` gets no cost manager, so a service cannot charge phlo (`rholang/src/rust/interpreter/reified/system_processes.rs:271-279`).
No test can show that a plan calls no service.
The review of a kind checks this part of the rule.

### KR-6: Add no protobuf field

**Statement.** A kind adds no field to a protobuf message ([specification, rule KR-6](specification.md#rule-kr-6)).
A kind builds each record from the present forms of a `Par`.

**Reason.** The host hashes the bytes of a serialized value (`rspace++/src/rspace/hashing/stable_hash_provider.rs:7-10`).
On `ca-canary`, the crate `models` writes these bytes by hand for `Par` and the messages in it.
So a new field needs new encoding code.
A value that holds a new field gets new bytes, so its channel hash, its event hash and the state root change ([decision 18](decision-register.md#decision-18)).
Such a change is a change of consensus, and it forks each network that has a state.

The Reified syntax added its fields with presence flags, so each term without these fields keeps its bytes (`models/src/rust/par_serde.rs:15-25`).
The kind seams work changes no record, no protobuf message and no event ([decision 146](decision-register.md#decision-146)).

*Changed by the base change to `ca-canary` ([decision 155](decision-register.md#decision-155)): the fields of the Reified syntax keep the bytes and the state roots of ordinary programs. Before, a new field changed the bytes of each `Par`. Each state root changed one time when the Reified syntax added its fields ([decision 112](decision-register.md#decision-112)).*

**Check.** No test of a kind checks this rule.
Two tests of the crate `casper` protect it for the node, because each compares a state root with a fixed value.
Table 49 lists them.

*Table 49. The tests that protect rule KR-6.*

| Test | Location | Fixed value |
|---|---|---|
| `empty_state_hash_should_be_the_same_as_hard_coded_cached_value` | `casper/tests/util/rholang/runtime_spec.rs:18` | The root of the empty state (`casper/src/rust/util/rholang/runtime_manager.rs:1729-1736`) |
| `state_hash_after_fixed_rholang_term_execution_should_be_hash_fixed_without_hard_fork` | `casper/tests/util/rholang/runtime_spec.rs:43` | The root after one fixed program |

### KR-7: Ship a kind as consensus code

**Statement.** A kind ships in a coordinated release of the node ([specification, rule KR-7](specification.md#rule-kr-7)).
Each validator links the same kinds.

**Reason.** A program names a kind with the URN of a factory.
A node without the kind has no value for that URN, so the deploy fails there with `UnknownUrnError` (`rholang/src/rust/interpreter/reduce.rs:1715-1748`).
A node with the kind runs the deploy.
The two nodes then compute two states for one block ([decision 27](decision-register.md#decision-27)).
The node has no flag that turns a kind on or off, because such a flag lets two validators differ.

**Check.** No test checks this rule.
Three things protect it.

- A kind is present exactly when the node binary links it, so one binary gives one set of kinds.
- The node calls `check_space_kinds` at its start, and a broken registry stops the start (`node/src/rust/runtime/setup.rs:339-341`).
- The release procedure of section 9 names the items that a release fixes.

### KR-8: Keep each op byte and each name stable

**Statement.** A kind takes an op byte that the function `is_kind_op` allows ([specification, rule KR-8](specification.md#rule-kr-8)).
The kind keeps each op byte, each `NAME` and each alias stable after its first release.

**Reason.** The op byte gives the op channel of a factory or of a process its id (`rholang/src/rust/interpreter/reified/system_channels.rs:37-51`).
A program that names the URN holds this channel as a name.
The [config record](glossary.md#config-record) of each space holds the names of its store and of its discipline.
The function `Family::of_config` finds the family of a stored space by these two names (`rholang/src/rust/interpreter/spaces/families.rs:492-494`).
A config record with an unknown name is inconsistent, and the function `family_of` returns the error `Inconsistent` for it (`rholang/src/rust/interpreter/spaces/factory/constructor.rs:199-214`).

**Check.** Table 50 lists the tests of the present state of the registry.

*Table 50. The tests of rule KR-8.*

| Test | Location | What the test checks |
|---|---|---|
| `kind_ops_are_the_free_ops` | `rholang/src/rust/interpreter/reified/system_channels.rs:962` | The op bytes that a kind can take, and that no built-in channel takes one of them |
| `space_family_channel_derives_the_urn_of_the_family` | `rholang/src/rust/interpreter/spaces/families.rs:1367` | `Family::channel` derives the URN from the two names. |
| `space_kind_check_names_a_factory_with_another_urn` | `rholang/src/rust/interpreter/spaces/families.rs:1588` | The registry check refuses a factory channel with another URN than its family. |
| `space_kind_check_names_a_reserved_op` | `rholang/src/rust/interpreter/spaces/families.rs:1625` | The registry check refuses a factory channel on a reserved op byte. |
| `space_kind_check_names_two_channels_with_one_op` | `rholang/src/rust/interpreter/spaces/families.rs:1663` | The registry check refuses two channels that share one op byte. |
| `space_kind_check_names_an_alias_that_repeats_a_urn` | `rholang/src/rust/interpreter/spaces/families.rs:1424` | The registry check refuses an alias that repeats a URN. |
| `space_kind_check_names_an_alias_outside_the_space_urns` | `rholang/src/rust/interpreter/spaces/families.rs:1450` | The registry check refuses an alias that does not start with `rho:space:`. |
| `space_kind_check_names_a_schema_key_without_a_rule` | `rholang/src/rust/interpreter/spaces/families.rs:1465` | The registry check refuses a schema key without a param rule. |

The kit check `check_registry` runs the registry check for the binary of a kind.
It also checks that the URNs, the op bytes and the body references are unique.
These tests check one build.
No test compares the op bytes and the names of two releases.
The code pins of section 9.3 protect this part, because each pin fails when the registry changes.

### KR-9: State the merge rule with the counter

**Statement.** A discipline states with `USES_COUNTER` whether two writes to one collection commute ([specification, rule KR-9](specification.md#rule-kr-9)).
A discipline whose result depends on the order of arrival sets `USES_COUNTER = true`.
Each of its operations then bumps the counter of its collection.

**Reason.** The merger of the host reads event logs, and it knows no kind (section 2.4.3).
The counter makes the order of a collection visible in the event log.
Two branches that each bump one counter record race on that record, so the merger refuses the merge.
Without a counter, two branches that each write one collection merge.
A wrong `false` therefore lets the merger combine two branches that no serial order explains.

**Check.** The kit check `check_merge` reads the field `ordered` of the discipline row, which holds the value of `USES_COUNTER`.
With `ordered = true`, the check `check_merge_ordered_race` requires that two writes of two branches race.
With `ordered = false`, the check `check_merge_unordered_writes` requires that the two writes merge.
The merged root must then be the root of both serial orders.

The check `check_merge_persistent_waiter` repeats the question for two fires of one persistent waiter.
The three checks run only for a family with durable values on a store with the routed layout (section 8.5).

## 8. The kind kit

### 8.1 Intuition

Each space family owes the host the same properties, and section 7 lists them.
The [kind kit](glossary.md#kind-kit) holds one copy of the check of each property.
A kind gives the kit its test texts and calls one function.
So the tests of a kind hold only what is special for the kind.

The kit is the file `rholang/tests/support/kind_kit.rs`, a support module of the integration tests of `rholang`.
The kit names no built-in store and no built-in discipline (`rholang/tests/support/kind_kit.rs:1-23`).
It reads each family and its qualifiers from the registry.
It reads the test texts of a family from the [kind profile](glossary.md#kind-profile) of the family.

A profile has two rows: one row for the store and one row for the discipline.
The kit composes the profile of a family from the two rows with the names of its URN.
The engine composes `GenericSpace<S, D>` from a store and a discipline in the same way.
So a kind with one new discipline writes one row, and each family of the discipline gets its profile.

### 8.2 The programs of a profile

A row holds Rholang texts.
The module `rholang/tests/support/family_programs.rs` puts the texts into a frame.
The frame creates a space of the family, draws the names `a` to `e` from the space, and runs the texts.
Each text sends its results on the name `out`, as a list that starts with a label.
A check compares the labels of a play with the labels that the row declares.

A text of a row is a `Part` or a block text.
A `Part` holds the text with two label lists.
The list `certain` holds the labels that each interleaving delivers.
The list `optional` holds the labels that only some interleavings deliver.

The kit plays these programs for a family.

- The family program holds the part of the discipline, a join of two names and the part of the store.
- The stored family holds two block texts. Block 1 leaves records and a waiter, and block 2 changes them.
- The merge rows send the two sample values of the discipline from two branches.

### 8.3 The row of a store

*Chunk 8.1. The row of a store: `rholang/tests/support/family_programs.rs:61-89`.*

```rust
/// Added by decision 146: the row of one outer store. Each family of the store takes its store
/// texts from this row.
#[derive(Clone, Copy, Debug)]
pub struct StoreProfile {
    /// The name of the store in a factory URN: `<S as OuterStore>::NAME`.
    pub name: &'static str,
    /// The named params that the constructor of the store needs, or the empty text.
    pub params: &'static str,
    /// The part of a family program that exercises the store. A store of values runs it over the
    /// name `e`. A store of units runs it over the handle `S` and the names `x` and `y`.
    pub part: Part,
    /// The payload shape that the store takes.
    pub payload: Payload,
    /// True when the store keeps the routed layout (A5). Each channel then has one data channel
    /// `D(sid,k)` and one counter `S(sid,k)`. The merge rows of the kind kit read both, so they
    /// run only on such a store. A store with a layout of its own pins its merge row in its own
    /// suite.
    pub routed: bool,
    /// The label of the result that [`StoreProfile::part`] delivers. The play checks look for it.
    pub result: &'static str,
    /// Block 1 of the stored family of the store, over `space`, `a` and `b`. The text is empty
    /// for a store whose layout needs no stored state of its own.
    pub state: &'static str,
    /// Block 2 of the stored family of the store. It delivers `take` and `fired`.
    pub touch: &'static str,
    /// The part that the store adds to block 3 of `support::blocks`, over the name `c`, or the
    /// empty text.
    pub block: &'static str,
}
```

Chunk 8.2 shows the row of the built-in HashMap store.

*Chunk 8.2. The row of the HashMap store: `rholang/tests/support/family_programs.rs:165-180`.*

```rust
/// Added by decision 146: the row of the HashMap store. Its part parks a persistent waiter.
pub const HASHMAP_STORE: StoreProfile = StoreProfile {
    name: "hashmap",
    params: "",
    part: Part {
        source: r#"for (@v <= e) { out!(["each", v]) } | e!(7)"#,
        certain: &["each"],
        optional: &[],
    },
    payload: Payload::Values,
    routed: true,
    result: "each",
    state: "",
    touch: "",
    block: "",
};
```

The part of this row parks a persistent waiter on the name `e` and sends one value.
The waiter delivers the label `each`, which is also the field `result`.
The three block fields are empty, because the routed layout needs no stored state of its own.
Table 51 tells which check reads each field.

*Table 51. The fields of a store row and their readers.*

| Field | Reader | Effect of the value |
|---|---|---|
| `name` | `Profiles::of` | The row serves each family whose URN has this store name. |
| `params` | The constructor of each program | The factory call gets these named params. |
| `part`, `result` | `check_play_replay`, `check_merge`, `check_cost` | The family program runs the part, and the play must deliver the result label. |
| `payload` | Each check | A store of units runs its own part alone, and it has no durable values. |
| `routed` | `check_merge` | The merge rows run only when the value is `true`. |
| `state`, `touch` | `check_checkpoint_reset` | A store row with a state gives the stored family of its families. |
| `block` | The suites of the three blocks of `support::blocks` | The kit run does not read the field. |

A new store that keeps the routed layout copies the HashMap row and changes the name.
Chunk 5.12 of the first example does this.

### 8.4 The row of a discipline

*Chunk 8.3. The row of a discipline: `rholang/tests/support/family_programs.rs:91-122`.*

```rust
/// Added by decision 146: the row of one discipline. Each family of the discipline takes its
/// discipline texts from this row.
#[derive(Clone, Copy, Debug)]
pub struct DisciplineProfile {
    /// The name of the discipline in a factory URN: `<D as Discipline>::NAME`.
    pub name: &'static str,
    /// The named params that the constructor of the discipline needs, or the empty text.
    pub params: &'static str,
    /// The part of a family program that exercises the discipline, over the names `a` and `b`.
    /// Each interleaving delivers the labels `take` and `peek`.
    pub part: Part,
    /// The same-space join of a family program, over the names `c` and `d`.
    pub join: Part,
    /// Block 2 of the warm and cold check of the kind kit, over the stored name `a`. It takes one
    /// record that the part leaves on `a`, delivers `again`, and stores one record back.
    pub again: &'static str,
    /// Block 1 of the stored family of the discipline, over `space`, `a` and `b`. The text is
    /// empty for a discipline without a stored family.
    pub state: &'static str,
    /// Block 2 of the stored family of the discipline. It delivers `take` and `fired`.
    pub touch: &'static str,
    /// The parts of the discipline in the three blocks of `support::blocks`.
    pub blocks: BlockParts,
    /// Two sample values that the discipline stores. The branches of a merge row send them. Two
    /// equal values say that the discipline keeps them as one class, so one take retires both.
    pub values: [&'static str; 2],
    /// The query of a take of the merge rows: the empty text, or a query that both values pass.
    pub query: &'static str,
    /// True when each operation on a collection bumps its counter:
    /// `<D as Discipline>::USES_COUNTER`.
    pub ordered: bool,
}
```

The built-in queue shows a complete row.
Its part is the constant `HEAD_PART`, which the stack shares.

*Chunk 8.4. The part of an order discipline: `rholang/tests/support/family_programs.rs:154-163`.*

```rust
/// Added by decision 146: the part of the Queue discipline and of the Stack discipline. `two`
/// fires only when the 2 reaches the head of `b`.
const HEAD_PART: Part = Part {
    source: r#"a!(1) | a!(2) | a!(3) |
for (@x <- a) { out!(["take", x]) } |
for (@y <<- a) { out!(["peek", y]) } |
for (@2 <- b) { out!(["two", 2]) } | b!(1) | b!(2)"#,
    certain: &["peek", "take"],
    optional: &["two"],
};
```

The part sends three values on `a`, takes one value and peeks one value.
Both labels are certain, because each interleaving delivers them.
The label `two` is optional, because the waiter on `b` fires only when the value 2 is the head.

*Chunk 8.5. The row of the Queue discipline: `rholang/tests/support/family_programs.rs:271-285`.*

```rust
/// Added by decision 146: the row of the Queue discipline. Its stored family is the queue of
/// the restart suites (design v3 section 10).
pub const QUEUE_DISCIPLINE: DisciplineProfile = DisciplineProfile {
    name: "queue",
    params: "",
    part: HEAD_PART,
    join: JOIN_PART,
    again: INTEGER_AGAIN,
    state: r#"a!(1) | a!(2) | a!(3) | for (@2 <- b) { out!(["fired", 2]) }"#,
    touch: r#"for (@x <- a) { out!(["take", x]) | a!(x + 10) } | b!(2)"#,
    blocks: INTEGER_BLOCKS,
    values: ["1", "2"],
    query: "",
    ordered: true,
};
```

Table 52 tells which check reads each field.

*Table 52. The fields of a discipline row and their readers.*

| Field | Reader | Effect of the value |
|---|---|---|
| `name` | `Profiles::of` | The row serves each family whose URN has this discipline name. |
| `params` | The constructor of each program | The factory call gets these named params. |
| `part`, `join` | `check_play_replay`, `check_merge`, `check_cost` | The family program runs both parts. The play must deliver the labels `take` and `peek` and the certain labels of the join. |
| `again` | `check_cost`, through `check_warm_cold` | Block 2 of the warm and cold check takes one record and stores one record. |
| `state`, `touch` | `check_checkpoint_reset` | The two blocks of the stored family. An empty state gives no stored family. |
| `values`, `query` | `check_merge` | The branches of a merge row send the two values, and a take uses the query. |
| `ordered` | `check_merge` | The value selects the race row or the merge row. It must equal `USES_COUNTER`. |
| `blocks` | The suites of the three blocks of `support::blocks` | The kit run does not read the field. |

Chunk 6.25 shows the row of a query discipline.

### 8.5 The one call

*Chunk 8.6. The run of the kind kit: `rholang/tests/support/kind_kit.rs:1390-1410`.*

```rust
/// The kind kit in one line (decision 146, finding F11). It runs the registry check of
/// `profiles`, and each check of this module for each family of `families`. A check runs the
/// parts that the qualifiers, the payload and the layout of a family allow. So the run is valid
/// for each registered family, which `space_kind_kit_runs_over_each_registered_family` shows
/// for the built-in rows. A kind calls it with the rows of
/// `Profiles::built_in` and its own rows ([`Profiles::with`]), and with its registered families.
pub async fn run(profiles: &Profiles, families: &[&'static Family]) {
    check_registry(profiles);
    for family in families {
        let profile = profiles
            .of(family)
            .unwrap_or_else(|| panic!("{family:?}: a family of the kit run has a profile"));
        for qualifier in played_qualifiers(&profile) {
            check_play_replay(&profile, qualifier).await;
        }
        check_qualifiers(&profile).await;
        check_checkpoint_reset(&profile).await;
        check_merge(&profile).await;
        check_cost(&profile).await;
    }
}
```

The function takes the rows and the families of a kind.
It first checks the registry, and it then runs five checks for each family.
A family without a profile stops the run with a panic, so no family passes without its checks.

A kind calls the function with the built-in rows and its own rows.
The call `Profiles::built_in().with(stores, disciplines)` adds the rows of a kind.
Chunk 5.13 and chunk 6.25 show the call of each example.

Table 53 tells what each of the six checks does and what a pass shows.

*Table 53. The six checks of the kind kit.*

| Check | What the check does | What a pass shows | Rule |
|---|---|---|---|
| `check_registry` | It runs `check_space_kinds`. It compares the URNs, the op bytes and the body references of each factory and each kind process. It looks for a registered family without a profile. | The registry of the binary is consistent, and no family misses the kit. | KR-8 |
| `check_play_replay` | It plays the family program with each qualifier that the program plays. It then runs rigged replay over the log of the play. | The play has no error and delivers each part. Rigged replay reproduces the play. | KR-2, KR-3 |
| `check_qualifiers` | It gives each qualifier to the constructor check of the factory. It reads the hot store after a `default` play and after a `temp` play. | The factory takes exactly the qualifiers of the registry. A `temp` space leaves no space channel. | KR-1 |
| `check_checkpoint_reset` | It plays block 1 and block 2 of the stored family. It resets to the root of block 1, restarts a runtime, and plays block 2 again. | A reset and a restart restore the state. Two plays of block 2 with the same events have one outcome and one cost. | KR-1 |
| `check_merge` | It merges the log of the family program over its pre-state. It then plays the merge rows in two branches. | The log covers each write of the program. Two branches merge or race as the counter of the discipline says. | KR-9 |
| `check_cost` | It certifies each play, and it checks that each play pays phlo. It plays block 2 on a warm runtime and on a cold runtime. | Replay gives the cost of play, and warm equals cold. | KR-4 |

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the checks replay with rigged replay, and `check_cost` counts no COMM records. Before, `check_play_replay` ran native replay over the rows of the play, and `check_cost` checked that each COMM had one record.*

A warm runtime is the runtime that created the space.
A cold runtime is a restarted runtime that reads the space from the store.

A check runs only the parts that a family allows.
Table 54 lists the parts that a family can miss.
Read this table for each new family, because a part that does not run proves nothing.

*Table 54. The parts of the kind kit that depend on the family.*

| Part | Runs when | What the author does when the part does not run |
|---|---|---|
| A play with a qualifier | The registry gives the family the qualifier. A program of values does not play with `seq`. | Nothing. The constructor check still refuses each other qualifier. |
| The sweep of `check_qualifiers` | The program plays with `default` and with `temp`. | Nothing. The play check of a `temp` program also requires that no volatile channel stays. |
| `check_checkpoint_reset` | The store row or the discipline row has a state, and the family keeps durable values. | Give the discipline row the fields `state` and `touch`. |
| The merge rows of `check_merge` | The family keeps durable values, and the store row has `routed = true`. | A store with a layout of its own has its merge test in its own suite. |
| The warm and cold part of `check_cost` | The family keeps durable values. | Nothing. A family without durable values has no cold state. |

The kit does not check the selection rule of a kind.
The tests of a kind check that rule, as the scenarios of section 6.12 do for the proof kind.
The kit also holds no cost comparison of one discipline with a host program.
Each built-in discipline has that comparison in its own suite, because each needs its own host program.

Two tests run the kit over the built-in families.
The test `space_kind_profiles_cover_the_registry` checks that each registered family has a profile (`rholang/tests/reified_families.rs:904`).
The test `space_kind_kit_runs_over_each_registered_family` runs the one call for each registered family (`rholang/tests/reified_families.rs:926`).

## 9. Release procedure

A kind is consensus code (section 2.4.5).
So the release of a kind is a release of the node that each validator installs.
This section tells what a release fixes, and it lists the steps and the pins.

The section ends where the code is ready for a release.
The campaign defines no activation height and no rollout procedure, because the rollout is a task of the operations owners ([decision 27](decision-register.md#decision-27)).

### 9.1 What a release fixes

Some items of a kind enter the state or the programs of a network.
Rule KR-8 keeps these items stable.
Table 55 lists them.

*Table 55. The items that the first release of a kind fixes.*

| Item | Where the item stays | What a change breaks |
|---|---|---|
| The op byte of a factory or of a process | The id `[0xE0, op]` of the op channel, which a program holds as a name | A deploy of an earlier block sends on another channel in replay, so its recorded rows do not fit. |
| The `NAME` of a store and of a discipline | The factory URN, and the fields `outer` and `inner` of each config record (`rholang/src/rust/interpreter/spaces/types/config.rs:57-70`) | The registry finds no family for a stored space, and the config record is inconsistent. |
| An alias URN | The text of each program that names the alias | A deploy that names the alias finds no value for the URN, and it fails. |
| A param key and the canonical form of its value | The field `params` of each config record | A plan reads another config from a stored record. |
| The form of a record and of a waiter policy | The host records of each stored space | A plan cannot read a stored record, or it reads another value. |
| The code of each plan step | Each validator | Replay stages another plan, and a valid block fails. |

The last row is the reason for rule KR-7.
A change of a plan step is a change of consensus code, as a change of the reducer is.

### 9.2 The steps

Do these steps for each new kind.

1. Put the declaration of the kind in a module of the crate `rholang`.
2. Take a free op byte for each factory and for each process.
3. Select each `NAME`, each alias and each param key as a final name.
4. Derive each factory channel with `Family::channel`.
5. Register the kind with one `SPACE_KINDS` static.
6. Write the rows of the kind kit, and call `kind_kit::run` with each family of the kind.
7. Write a test for each selection rule and for each error of the kind.
8. Review each plan step against the rules KR-1, KR-2 and KR-5.
9. Update the code pins of section 9.3.
10. Update the document pins and the policy pins of section 9.4.
11. Give the items of Table 55 to the operations owners, who stage the rollout.

The registration of the VectorDB services is the model of step 1 and step 5 (`rholang/src/rust/interpreter/reified/vectordb_services.rs:477-482`).
The function `is_kind_op` names the free op bytes of step 2 (`rholang/src/rust/interpreter/reified/system_channels.rs:132-134`).
The function of step 4 makes the URN equal to the names of the family, so the registry check cannot find a difference.
No test proves the three rules of step 8, so the review is a necessary step.

These commands run the tests of the two example kinds and the kit run over the built-in families.

```bash
cargo test --release -p rholang --test reified_kind_plugin
cargo test --release -p rholang --test reified_query_kind_plugin
cargo test --release -p rholang --test reified_families space_kind
```

### 9.3 The code pins

A kind of the crate `rholang` is a part of each test binary of that crate.
So the tests that count the registry change their numbers.
Table 56 lists these tests.

*Table 56. The tests that pin the size of the registry.*

| Test | Location | What the test pins |
|---|---|---|
| `space_kind_registry_holds_the_wired_families` | `rholang/src/rust/interpreter/spaces/families.rs:1242` | The library holds 1 kind, with no kind family and no kind process. |
| `space_factory_rows_are_the_registered_factories` | `rholang/src/rust/interpreter/spaces/factory/urn.rs:436` | The registry holds 32 families, and none is a family of a kind. |
| `space_kind_profiles_cover_the_registry` | `rholang/tests/reified_families.rs:904` | The sizes of five sets of profiles: 32, 24, 6, 5 and 26 |
| `a_kind_registered_in_a_test_plugs_into_the_registry` | `rholang/tests/reified_kind_plugin.rs:206` | The test binary holds 2 kinds, 35 families and 36 body references. |

Each number of the table is the value of the code that this document describes.
A new kind of the library also adds its rows to `Profiles::built_in` (`rholang/tests/support/family_programs.rs:434-453`).
Without these rows, the two kit tests of section 8.5 fail, because a registered family has no profile.

### 9.4 The document pins and the policy pins

A kind of the library adds at least one `mod` line to a module file.
So the lines after the new line move, and each pin of these lines must follow.
Package KP-7a of the kind seams work makes this upkeep for the code packages before it ([decision 144](decision-register.md#decision-144), [decision 146](decision-register.md#decision-146)).
A release of a kind makes the same upkeep.
Table 57 lists the classes of pins with their checkers [[KSPLAN](#ref-ksplan)].

*Table 57. The classes of pins and their checkers.*

| Class of pin | Where the pins are | Checker |
|---|---|---|
| Rust line citations of the documents | The documents of this directory | `doc_lint.py`, rule `rust-cite` |
| Rust line citations of the formal files | The Rocq files and the TLA+ modules under `formal/` | `check-model-map.py` |
| Line pins of the policy files | `scripts/verify-reified/closure-policies.json` and `fips-conformance-matrix.json` of this directory | `check-closure.py` and `check-fips-matrix.py` |
| Pattern pins | `scripts/verify-reified/complete-policies.json` | `check-complete.py` |
| The footprint policy, which lists each new file | The policy file of the footprint checker | `check-footprint.py` |
| Test names | `scripts/verify-reified/consensus-checklist.json` and the test-port ledger | `check-consensus-checklist.py`, and `generate-test-port-ledger.py` with the option `--check` |
| Item names of the model maps | `formal/reified-rspaces-model-map.json` and `formal/reified-rspaces-invariant-map.json` | `check-model-map.py` and `check-invariant-map.py` |
| Text constants of the mutant scripts | The mutant scripts of `scripts/verify-reified/` | The mutant scripts themselves |

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): before, the row of the formal files also named the two audit scripts of `scripts/audit/`. These scripts check the citations of the Casper documents. On `ca-canary`, they read `docs/theory`, which that base does not have, so the checker list does not run them.*

The file `scripts/verify-reified/checker-commands.txt` lists the commands of the checkers, one command in each line.
[Verification, section 10](verification.md#10-running-the-checks-locally) describes each checker and its data.
The kind seams work changes a formal file only where a name or a citation of the file became stale ([decision 144](decision-register.md#decision-144)).

## 10. Limits

This section states what a kind cannot do, with the reason for each limit.
The kind seams plan gives each reason [[KSPLAN](#ref-ksplan)].

### 10.1 Limits of the seams

Table 58 lists the limits of the seams.

*Table 58. The limits of the seams of a kind.*

| Limit | Fact of the code | Reason |
|---|---|---|
| The set of join windows is closed. | `JoinWindow` is an enum with five variants, and a kind selects one (`rholang/src/rust/interpreter/spaces/generic.rs:503-521`). | A window from outside the engine can change the row order of a join ([decision 138](decision-register.md#decision-138)). |
| The bound of a side has two forms. | `SideBound` has the variants `Cell` and `Records`, with one error each (`rholang/src/rust/interpreter/spaces/generic.rs:523-531`). | An error at a position of the state commits the operations that the job staged before it, and replay must raise it at the same place ([decision 158](decision-register.md#decision-158)). So the set of these errors is fixed. |
| A store of a kind keeps the routed layout. | The trait `JoinSource` is private to the crate (`rholang/src/rust/interpreter/spaces/join.rs:897`). | A store with the routed layout uses the keyed source of the engine, so no kind needs the trait. |
| A PathMap space has no query window. | The PathMap source refuses a discipline with the window `Query` (`rholang/src/rust/interpreter/spaces/pathmap/join.rs:726-729`). The test `pathmap_source_refuses_the_query_window` checks the refusal. | A query over the paths of a prefix needs a new selection rule, which is new behavior. |
| A family has the form `GenericSpace<S, D>`. | No other type implements `FamilySpace` (`rholang/src/rust/interpreter/spaces/generic.rs:3794`). | A space with one plane fits a keyed store with one channel, so no kind needs another form. |
| The host matcher binds each pattern. | The query window selects records, and the staged view binds each pattern (section 6.5). | The row check of replay stays with the host. |
| The envelope of a record has no slot for the key of a new kind. | The datum envelope has four slots: the tag, the order, the priority and the embedding (`rholang/src/rust/interpreter/spaces/record.rs:259-266`). A query kind computes the key of a record from its payload (step `record_key`, section 6.5.4). | The plain decoder accepts only an empty priority slot and an empty embedding slot (`rholang/src/rust/interpreter/spaces/record.rs:282-292`). Shared code outside the join engine uses the plain decoder, for example for the head record that the head driver meets (`rholang/src/rust/interpreter/spaces/generic.rs:2716-2721`). So a key in the envelope needs a change of the shared code that decodes a record. |
| A list-mode bind stands alone. | A list-mode bind in a join fails with `ListModeInJoin` (section 6.5.5). | A list-mode receive has one bind. |
| Some keys have fixed rules in the crate `models`. | The keys `priority`, `k`, `results`, `threshold` and `metric` have a fixed range for a literal value (`models/src/rust/reified/validation.rs:208-234`). | The normalizer reads these rules, and `models` cannot depend on `rholang`. |
| A plan gets no block data. | The environment of an operation holds the store, the cost manager, the charges of the job, the volatile registry and the origin (`rholang/src/rust/interpreter/spaces/agent.rs:81-97`). | A plan is a function of the staged view, the operation and the picks (KR-2). |
| A kind has no merge rule of its own. | The one merge item of a kind is `USES_COUNTER`. | The merge stays with the host, which reads event logs and knows no kind (KR-9). |
| The node loads no kind at run time. | The linker fills the slice `SPACE_KINDS`, and the node has no flag for a kind. | A flag lets two validators differ (KR-7). [Decision 17](decision-register.md#decision-17) postpones the registration at run time. |
| The kind kit serves the kinds of `rholang`. | The kit is a support module of the integration tests of that crate. | No kind is in another crate. |
| No formal model states the rules of a kind. | The formal files keep the scope of the built-in families. | Each model states the behavior that it stated before the kind seams work ([decision 144](decision-register.md#decision-144)). |

*Changed by the base change to `ca-canary` ([decision 158](decision-register.md#decision-158)): an error at a position of the state commits the operations that the job staged. Before, such an error committed an anchor ([decision 92](decision-register.md#decision-92)).*

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the environment of an operation holds the cost manager and the charges of the job. Before, it held the budget of the old base.*

Two classes of spaces follow from the table as not supported.
A space whose records expire with time needs a clock, and a plan gets no block data.
A space with a merge rule of its own, such as a counter that merges by addition, needs a merger that knows the kind.

### 10.2 What a MeTTaTron space needs

[Decision 2](decision-register.md#decision-2) holds the MeTTaTron space.
This document does not design that space.
The kind seams plan lists the needs KM-1 to KM-13 of such a space and maps each need to a seam [[KSPLAN](#ref-ksplan)].
Table 59 gives the state of each need.

*Table 59. The needs of a MeTTaTron space and the seams.*

| Need | Content | Seam | State |
|---|---|---|---|
| KM-1 | An atom plane | One channel of a keyed store, or the PathMap store with atoms as paths | A seam exists. |
| KM-2 | An assert with a count | A send. The records of a channel are a multiset. | A seam exists. |
| KM-3 | A query by unification with all results in one COMM | The query window in list mode: the step `list_selection` | A seam exists since [decision 138](decision-register.md#decision-138). |
| KM-4 | A query that waits | A parked waiter with a query policy, then the steps `flight_eligibility` and `list_offer` | A seam exists since decision 138. |
| KM-5 | Bindings as the delivered data | The step `single_data` | A seam exists since decision 138. |
| KM-6 | A conjunction with shared variables | One bind whose query holds each conjunct. The binds of a join share no variable. | A seam exists since decision 138. |
| KM-7 | The processes `rho:metta:eval` and `rho:metta:step` | The field `processes` of a `SpaceKind`, with a kind handler | A seam exists since [decision 145](decision-register.md#decision-145). |
| KM-8 | The URN `rho:space:metta` | An alias of a kind family: `Family::aliased` | A seam exists since decision 145. |
| KM-9 | A fast index | A derived index beside the host records, which the commit capture feeds | A seam exists since decision 138. |
| KM-10 | An index that is exact for the staged view | None | Not available |
| KM-11 | Fuel for unification and evaluation | None. A space meters each row as a host operation, and no charge prices the other steps of a plan (KR-4). | Not available. It is an open prerequisite of [decision 17](decision-register.md#decision-17). |
| KM-12 | MeTTa values as `Par` | The conversion functions of MeTTaTron, which the kind seams plan records | Outside this repository |
| KM-13 | Replay, checkpoint and merge | The host | No code, for a space that obeys KR-1 to KR-8 |

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): a space meters each row as a host operation. Before, the row KM-11 said that a space meters COMMs and stored bytes only.*

The proof kind of section 6 shows the seams of KM-3 to KM-9 with integer keys.
It shows no MeTTa semantics.

Five decisions stay with the held lane, and this document makes none of them.
Table 60 lists them with the facts that the kind seams plan records.

*Table 60. The decisions of the held MeTTa lane.*

| Decision | Why the seams do not decide it |
|---|---|
| The authority of the atoms | Rule KR-1 makes the host records the authority, and a trie of atoms is then a derived index. State of an engine outside the host records needs its own checkpoint and replay, which is a consensus change. |
| The scale of a query | Without KM-10, a query scans the records of its channel. The plane then needs a record bound, or the PathMap store with a ground prefix as its index. |
| A query that does not consume | The grammar attaches a query only to a linear bind. The lane selects persistent atoms, a restore rule or a grammar change. |
| Fuel | Decision 17 names the purity obligations and the fuel obligations as open prerequisites. |
| The crate graph | The kind seams plan records that MeTTaTron pins other revisions of shared crates than the node. |

Only the user lifts the hold of the lane.

## References

<a id="ref-eglt76"></a>[EGLT76] K. P. Eswaran, J. N. Gray, R. A. Lorie, and I. L. Traiger, "The notions of consistency and predicate locks in a database system," *Communications of the ACM*, vol. 19, no. 11, pp. 624–633, 1976. [doi:10.1145/360363.360369](https://doi.org/10.1145/360363.360369)

<a id="ref-fips-rrs"></a>[FIPS-RRS] M. Stay and L. G. Meredith, "Reifying RSpaces," F1r3fly Improvement Proposal, 2025-09-26. [FIPS repository, approved/2025-09-26-Reifying-RSpaces](https://github.com/F1R3FLY-io/FIPS/blob/main/approved/2025-09-26-Reifying-RSpaces/Reifying%20RSpaces.md)

<a id="ref-gel85"></a>[Gel85] D. Gelernter, "Generative communication in Linda," *ACM Transactions on Programming Languages and Systems*, vol. 7, no. 1, pp. 80–112, 1985. [doi:10.1145/2363.2433](https://doi.org/10.1145/2363.2433)

<a id="ref-knu84"></a>[Knu84] D. E. Knuth, "Literate programming," *The Computer Journal*, vol. 27, no. 2, pp. 97–111, 1984. [doi:10.1093/comjnl/27.2.97](https://doi.org/10.1093/comjnl/27.2.97)

<a id="ref-ksplan"></a>[KSPLAN] "Reified RSpaces: review of reuse and extension, and a refinement plan," approved by the user on 2026-12-01. Session plan file `vectorized-imagining-dragonfly.md` in `[HOME]/.claude/plans/`, outside the repository. The epic `reified-rspaces-kind-seams` (pgmcp id 14747) tracks its packages.

<a id="ref-mr05"></a>[MR05] L. G. Meredith and M. Radestock, "A reflective higher-order calculus," *Electronic Notes in Theoretical Computer Science*, vol. 141, no. 5, pp. 49–67, 2005. [doi:10.1016/j.entcs.2005.05.016](https://doi.org/10.1016/j.entcs.2005.05.016)

<a id="ref-par72"></a>[Par72] D. L. Parnas, "On the criteria to be used in decomposing systems into modules," *Communications of the ACM*, vol. 15, no. 12, pp. 1053–1058, 1972. [doi:10.1145/361598.361623](https://doi.org/10.1145/361598.361623)

<a id="ref-sch90"></a>[Sch90] F. B. Schneider, "Implementing fault-tolerant services using the state machine approach: a tutorial," *ACM Computing Surveys*, vol. 22, no. 4, pp. 299–319, 1990. [doi:10.1145/98163.98167](https://doi.org/10.1145/98163.98167)
