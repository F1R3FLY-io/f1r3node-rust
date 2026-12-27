# Reified RSpaces specification

This specification states the required behavior of the native spaces of Reified RSpaces.
A [native space](glossary.md#native-space) is a [space](glossary.md#space) that the node implements, and a Rholang program creates it with a [factory](glossary.md#factory).
Each rule below states what a correct implementation must do, and not how the code does it.
The [design](design.md#native-spaces) explains how the current code meets each rule.
The [agent API](agent-api.md) states the calls, the replies, and the errors that a program sees.

The [decision register](decision-register.md) is normative, and this specification follows it.
Where this specification and the register differ, the register applies.

## Contents

- [Scope of this version](#scope-of-this-version)
- [Terms and notation](#terms-and-notation)
- [1. Space model](#1-space-model)
- [2. Outer stores](#2-outer-stores)
- [3. Inner collections](#3-inner-collections)
- [4. Qualifiers](#4-qualifiers)
- [5. Theories](#5-theories)
- [6. Constructs that fail closed](#6-constructs-that-fail-closed)
- [7. Conformance](#7-conformance)
- [8. Play and rigged replay](#8-play-and-rigged-replay)
- [9. System processes of the VectorDB family](#9-system-processes-of-the-vectordb-family)
- [10. The ChromaDB mirror](#10-the-chromadb-mirror)
- [11. Determinism](#11-determinism)
- [12. Space kinds](#12-space-kinds)
- [References](#references)

## Scope of this version

This version states the rules of every [space family](glossary.md#space-family) of Reified RSpaces:

- the [space model](#1-space-model), which every family shares
- the [outer stores](#2-outer-stores): HashMap, Array, Vector, PathMap and HashSet
- the [inner collections](#3-inner-collections): queue, bag, cell, stack, set, priority queue and VectorDB, with the receive queries and the joins of one space
- the [qualifiers](#4-qualifiers) `"default"`, `"temp"` and `"seq"`, and the builtin [theories](#5-theories)
- the spaces that [user agents](#6-constructs-that-fail-closed) implement
- [play and rigged replay](#8-play-and-rigged-replay), the [system processes of the VectorDB family](#9-system-processes-of-the-vectordb-family) and the [ChromaDB mirror](#10-the-chromadb-mirror)
- the [determinism](#11-determinism) of every operation
- the rules for a [space kind](#12-space-kinds): its registry, its query window, its engine route, its commit capture and its system processes

Each section of a family states the items of its extension point, so that a reader can compare the families.
Phase P12 adds the installed theories of F1r3lang and its rule of `where` guards ([decision 37](decision-register.md#decision-37)).
It also adds TensorLogic ([decisions 62 to 65](decision-register.md#decision-62)), after the F1r3lang merge.
Table 1 gives the phase that wrote each section.

*Table 1. The sections and the phases that wrote them.*

| Phase | Sections | Content |
|---|---|---|
| P4 | [1](#1-space-model), [2.1](#21-hashmap), [3.0](#30-ordered-collections), [3.1](#31-queue), [4.1](#41-default) | The space model, the HashMap store, the ordered collections, the queue and the default qualifier |
| P5 | [2.2](#22-array) to [2.6](#26-the-pathmap-store), [3.2](#32-bag) to [3.8](#38-joins) | The Array, Vector and PathMap stores with the allocator, the bag, set, stack, cell and priority-queue disciplines, the receive queries and the joins of one space |
| Decision 47, after P5, and the base change to `ca-canary` ([decisions 156 and 157](decision-register.md#decision-156)) | [8](#8-play-and-rigged-replay) | Play and rigged replay |
| P6 | [3.9](#39-vectordb), [9](#9-system-processes-of-the-vectordb-family), [10](#10-the-chromadb-mirror) | The VectorDB discipline, the system processes of the family and the ChromaDB mirror |
| P7 | [2.7](#27-hashset), [4.2](#42-temp), [4.3](#43-seq), [5](#5-theories) | The HashSet store, the `temp` and `seq` qualifiers with the sweep and the dangling ids, and the theories |
| P8 | [6](#6-constructs-that-fail-closed) | The spaces that user agents implement |
| P10 | [11](#11-determinism) | The rules of determinism, with a replay trace and a merge trace |
| [Decisions 138 to 152](decision-register.md#decision-138) | [1.5](#15-families), [7](#7-conformance), [12](#12-space-kinds) | The registry of space kinds, the query window, the engine route, the commit capture, the system processes of a kind, the rules for a space kind and the tests of their fail-closed facts |

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): section 8 states play and rigged replay. Before, it stated the native execution of decision 47.*

## Terms and notation

The [glossary](glossary.md) defines each linked term.
Table 2 defines the symbols of the rules.
A sentence with the word "must" states a requirement.
The labels KR-1 to KR-9 name the rules of the kind seams plan [[KSPLAN](decision-register.md#ref-ksplan)] for a [space kind](glossary.md#space-kind), and the [register](decision-register.md#terms-used-in-this-register) defines them.

*Table 2. The symbols of this specification.*

| Symbol | Meaning |
|---|---|
| $`s`$ | A native space. |
| $`\mathit{sid}`$ | The [space id](glossary.md#space-id) of $`s`$: 32 bytes. |
| $`c`$ | A channel: a `Par` value, after the reducer removes its bundle. |
| $`k = \mathrm{key}(c)`$ | The [collection key](glossary.md#collection-key) of the channel $`c`$ in the outer store of $`s`$. |
| $`R`$ | The records of one [collection](glossary.md#collection): a finite set of pairs $`(o, d)`$ of an order $`o`$ and a datum $`d`$. |
| $`W`$ | The waiters of one collection: a finite set of pairs $`(o, w)`$ of an order $`o`$ and a waiting continuation $`w`$. |
| $`v`$ | The value of the [collection counter](glossary.md#collection-counter) of a collection. |
| $`\mathrm{match}(w, d)`$ | True when the pattern of $`w`$ matches the payload of $`d`$ and the guard of $`w`$ accepts the bindings. |
| $`\mathrm{head}(X)`$ | The entry of the side $`X`$ that interacts next. Rule QD-1 defines it for a queue. |

## 1. Space model

### 1.1 Spaces

**Rule SM-1: identity.** A native space has a space id of 32 bytes.
The factory derives the id from the random state $`r`$ of the call ([decision I-19](decision-register.md#i-19)):

```math
\mathit{sid} = \mathrm{next}\bigl(\mathrm{split}_{\mathtt{0x01}}(\mathrm{split}_{\mathtt{0xE0}}(r))\bigr)
```

A second creation with one random state gives the same id, so it must abort the deploy with `SpaceAlreadyExists`.
The abort is the same in play and in replay.

**Rule SM-2: configuration.** A native space has exactly one [config record](glossary.md#config-record).
The record holds the map of Table 3, and nothing changes the map after the creation ([decision I-17](decision-register.md#i-17)).
A collection operation, a handle method, and `getSpaceAgent` read the map, and none of them writes it.

*Table 3. The entries of the config map.*

| Key | Value | Value of a `hashmap:queue` space without params |
|---|---|---|
| `"spaceId"` | A byte array of 32 bytes | The space id |
| `"outer"` | A string that names the outer store | `"hashmap"` |
| `"inner"` | A string that names the inner collection | `"queue"` |
| `"qualifier"` | A string that names the qualifier | `"default"` |
| `"params"` | A map from the named factory params to their values | `{}`, because the family takes no param |
| `"theory"` | `Nil`, or one `GByteArray` with the canonical bytes of the identity of the theory of the space (Rule TH-2) | `Nil` |

**Rule SM-3: existence.** An operation on a space without a config record must abort the deploy.
The code is `DanglingName` when the program reaches the space through a space name, and `DanglingHandle` in every other case.
So every operation has a defined result, also on a reference whose space does not exist.

### 1.2 Collections

**Rule SM-4: collections.** A native space holds one collection for each collection key.
The outer store of the family maps each channel to its key (section [2](#2-outer-stores)).
A collection exists from the first operation on it, and it never needs a separate creation.

**Rule SM-5: isolation.** An operation on a collection reads the config record of its space.
It changes only its collection, the counter of that collection, and, on the first operation, the [space counter](glossary.md#space-counter).
Two collections share no record and no waiter.

### 1.3 Entries and operations

**Rule SM-6: entries.** A collection holds records and waiters.
A record is a datum with its order, and a waiter is a waiting continuation with its order.
A record keeps the payload, the persistence flag, and the random state that the operation gave it.
The waiter of a receive with one bind has one bind.
A join waiter has one bind for each channel of its receive, and it waits on all its channels at once ([section 3.8](#38-joins)).

**Rule SM-7: operations.** A program reaches a collection with two operations, which Table 4 lists.
Each operation has the persistence flag of its form, and a consume also has a peek flag.

*Table 4. The operations on a collection.*

| Operation | Program forms | Flags |
|---|---|---|
| Produce | `c!(d…)`, `c!!(d…)`, and the handle method `produce`, also with `persistent=true` | persistent |
| Consume | `for (p <- c)`, `for (p <= c)`, and `for (p <<- c)` | persistent (`<=`), peek (`<<-`) |

**Rule SM-8: atomicity.** Each operation runs as one [space transaction](glossary.md#space-transaction), and a transaction that succeeds commits all its effects in one commit ([decision 19](decision-register.md#decision-19)).
A staging can fail after the checks of the config and of the input.
Then the transaction commits the operations that it staged before the error, and the error fails the deploy (`rholang/src/rust/interpreter/spaces/generic.rs:32-43`, [decision 158](decision-register.md#decision-158)).
The events, the charges, the replay, and the merge of the operation are those of the equivalent host operations.
An abort of the deploy reverts every operation of the deploy, as for host operations.

*Changed by the base change to `ca-canary` ([decision 158](decision-register.md#decision-158)): a transaction whose staging fails commits what it staged before the error. Before, a transaction committed all its effects or none.*

**Rule SM-8a: host charges.** Each produce or consume of a space transaction charges as the [host operation](glossary.md#host-operation) that it is ([decision 157](decision-register.md#decision-157)).
A COMM is the result of the operation that triggered it.
Each operation charges through the functions with which `ChargingRSpace` charges a host operation, in this order (`rholang/src/rust/interpreter/reified/charges.rs:1-28`):

1. the nesting checks and the issue charge: `check_nesting`, then `produce_issue` or `consume_issue` with `charge_reserving`
2. the log of the event
3. the search charge: play charges the work of the search when searches are not free (`rspace++/src/rspace/rspace/space_play.rs:11-15`).
   In replay, a row makes no search charge of its own, because replay prices the searches of play from the log of play (`rspace++/src/rspace/replay_rspace/space_replay.rs:12-26`).
4. the result charge of `handle_result`, or of `left_in_space_match` under the rule `LeftInSpace`

The cost schedule, the COMM ledger, the stored bytes and the holds of `ca-canary` apply as for a host operation.
An operation that issues a stored record again charges as the host form of that issue, under `membrane::settling`.
So the log and the charges of a space operation are those of the equivalent host program.
A charge that runs out of phlo stops the operation where the host program stops, in play and in replay.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): each operation charges through the functions of the host, in host order. Before, a legacy deploy paid the legacy charges of Option P around the observer calls of each operation ([decision 45](decision-register.md#decision-45)).*

**Rule SM-9: determinism.** The result of an operation depends only on the operation, its random state, and the committed state of its collection.
It must not depend on the list order of the store, on a restart, or on the timing of threads.

### 1.4 Routing

**Rule SM-10: routing.** The reducer gives each channel exactly one [routing class](glossary.md#routing-class), and the class decides the space of the channel.
Table 5 states the rules, and section [N5 of the design](design.md#n5-routing-and-scope) shows their algorithm.
A program that uses no Reified syntax and holds no space name must route every channel to the default space.

*Table 5. The routing rules.*

| Rule | Channel | Space |
|---|---|---|
| R1 | A byte name, an op channel, a config, handle, matcher, or body id, or an ordinary unforgeable name | The default space |
| R2 | A storage channel: a data, path-index, allocator, or counter id | The default space |
| R3 | A [space name](glossary.md#space-name) of the space $`s`$ | The collection $`\mathrm{key}(c)`$ of $`s`$, in every [use context](glossary.md#use-context) |
| R4 | A name of a user agent | The user agent. Since P8 step 2 a send becomes the call `A!(sink, "produce", raw, [d…])` on the agent. Since P8 step 3 a receive whose channels all route to the agent becomes its matcher receives, its body receive, and the call `A!(sink, "consume", pairs, arrow, b)` on the agent |
| R5 | Any other channel, such as `@"jobs"` | The collection $`\mathrm{key}(c)`$ of the native space of the use context, the user agent of the use context with the channel as its raw channel (P8), or the default space without a use context |
| R6 | A channel that routes to a collection of a native space | The operation uses the data channel $`D(\mathit{sid}, k)`$ of the collection |
| R7 | The reply channel of a system process | The rules R1 to R5 without a use context. Since P8 step 2, the bundle with both flags of a name of a user agent also routes to its agent (R7A) |

### 1.5 Families

A family pairs one outer store with one inner collection, for example `hashmap:queue`.
Its factory creates the spaces of the family, and its agent runs their operations.

**Rule FA-1: registration.** A built-in family is registered exactly when it has a factory row and the registry of [space kinds](glossary.md#space-kind) holds it (`rholang/src/rust/interpreter/spaces/factory/urn.rs:206`, `rholang/src/rust/interpreter/spaces/factory/urn.rs:266-273`).
Each family of a registered kind is registered with the factory channel of its registration (`rholang/src/rust/interpreter/spaces/factory/urn.rs:234-240`).
A registered family whose factory has the op byte $`i`$ binds its URN to `bundle+{[0xE0, i]}`, and it installs its factory with the body reference $`200 + i`$.
The op byte of a built-in family is its family index.
An unregistered family has no URN binding, so a program that names it fails before any space work.

*Changed by [decision 127](decision-register.md#decision-127): before, a family was registered exactly when it had a factory row and an arm of the family dispatch. The registry now holds each family, and no family has a dispatch arm.*

**Rule FA-2: dispatch.** The family agent reads the config of the space once and runs the agent of the family that the config names (`rholang/src/rust/interpreter/spaces/families.rs:818-827`).
The dispatch tries the built-in families in a fixed order: `hashmap:queue`, ascending family index, the PathMap families, the VectorDB families, then the HashSet families (`rholang/src/rust/interpreter/spaces/families.rs:395-428`).
The families of the registered kinds come last, so a later phase or a new kind changes no earlier dispatch (`rholang/src/rust/interpreter/spaces/families.rs:567-569`).
Each family that it tries compares the names of the config with its URN once (`rholang/src/rust/interpreter/spaces/families.rs:497-499`).
A config that names no registered family fails with `FamilyUnavailable`.

The URNs of the registered families are unique (rule RG-1).
So the order of the dispatch decides how many comparisons run, and it never decides the family.

*Changed by [decision 89](decision-register.md#decision-89): each comparison reserved host work before the merge of `4c58a925f`. A comparison now charges nothing.*

*Changed by [decision 127](decision-register.md#decision-127): before, the dispatch was a list of arms, one arm for each built-in family. The registry now gives the families, with the built-in families in the same order.*

**Rule FA-3: aliases.** The FIPS alias `rho:space:HashMapBagSpace` names the channel of `hashmap:bag` (`rholang/src/rust/interpreter/reified/system_channels.rs:339-343`).
The FIPS alias `rho:space:PathMapSpace` names the channel of `pathmap:bag` (`rholang/src/rust/interpreter/reified/system_channels.rs:347-351`).
An alias is registered exactly when its family is registered, and both URNs bind the same capability.
`getSpaceAgent` replies that capability for every space of the family ([decision 33](decision-register.md#decision-33)).

A family of a registered kind can have aliases too ([decision 145](decision-register.md#decision-145), `rholang/src/rust/interpreter/spaces/families.rs:469-471`).
Each such alias must start with `rho:space:`, and it must repeat no URN of a system channel (rule RG-1).
The registration gives each alias the factory of its family, so the alias and the URN of the family bind the same capability (`rholang/src/rust/interpreter/spaces/factory/urn.rs:247-261`).

**Rule FA-4: constructor schemas.** Table 1a lists the named params that the factory of each family accepts and requires (`rholang/src/rust/interpreter/spaces/factory/defaults.rs:117-119`).

*Table 1a. The constructor schemas of the families of P5 and P7.*

| Families | Params | Required |
|---|---|---|
| `hashmap`, `pathmap`, `vector`, `hashset`: bag, queue, stack, set, cell | none | none |
| `hashmap`, `pathmap`, `vector`, `hashset`: `priorityqueue` | `priorities` | none |
| `array`: bag, queue, stack, set, cell | `cyclic`, `size` | `size` |
| `array`: `priorityqueue` | `cyclic`, `priorities`, `size` | `size` |

The VectorDB families of P6 have the schema of section [3.9](#39-vectordb).
The HashSet families take the params of their discipline only (rule HS-7).

A family of a registered kind has the schema and the required params of its registration ([decision 145](decision-register.md#decision-145), `rholang/src/rust/interpreter/spaces/families.rs:436-463`).
Each key of a schema must have a [param rule](glossary.md#param-rule), which the discipline or the outer store of the family gives.
The rule of the discipline applies first (`rholang/src/rust/interpreter/spaces/families.rs:586-588`).
A param rule gives the canonical form of a value that it accepts, and it refuses each other value.

**Rule FA-5: param values.** `size` is a `GInt` in $`[1, 2^{63}-1]`$, and `cyclic` is a `GBool` (F7).
`priorities` is a `GInt` of at least 1 ([decision I-10](decision-register.md#i-10)).
The bit sets of a value do not count, and a value with the connective flag fails (`rholang/src/rust/interpreter/spaces/factory/defaults.rs:136-151`).

**Rule FA-6: gate order.** The gates of a constructor run in this order, and every gate runs before the space exists (`rholang/src/rust/interpreter/spaces/factory/constructor.rs:74-124`):

1. the schema (`FamilyUnavailable`)
2. the parse (`BadConstructorArgument`)
3. the qualifier (`BadConstructorArgument`)
4. the theory (`BadConstructorArgument`, `UnknownTheory`, Rule TH-4)
5. positional params (`PositionalParamsUnsupported`)
6. unknown keys in bytewise order (`UnknownParam` with the nearest key within two edits)
7. missing required keys (`MissingParam`)
8. values in bytewise key order (`InvalidParam`)
9. the [creation rule](glossary.md#creation-rule) of the discipline of the family (the error of the rule)

Gate 9 checks the qualifier together with the canonical params, after each param passed gate 8 (`rholang/src/rust/interpreter/spaces/generic.rs:763-768`).
The default rule accepts every creation, and rule VD-1 states the creation rule of the VectorDB families.

*Changed by [decision 90](decision-register.md#decision-90) (C6, step D): gate 3 also refused `seq` with `QualifierUnavailable` in legacy execution. Spaces now run only in native execution, and a factory call outside it fails with `RuntimeUnavailable` before gate 1.*

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): spaces run in the play, the rigged replay and the reporting of `ca-canary`. Only a reducer without a host store fails a factory call with `RuntimeUnavailable`, before gate 1 (`rholang/src/rust/interpreter/reified/factory.rs:98`). Before, spaces ran only in native execution, and a factory call outside it failed with `RuntimeUnavailable`.*

*Changed by [decision 145](decision-register.md#decision-145): before, the constructor held gate 9 as the mirror check of the VectorDB families. Gate 9 is now the creation rule of the discipline of each family.*

**Rule FA-7: stored params.** The config holds each named param in the canonical form of its rule, and an absent optional param stays absent (`rholang/src/rust/interpreter/spaces/factory/constructor.rs:179-196`).
The readers apply the defaults: an Array space without `cyclic` is fixed, and a priority queue without `priorities` has no bound on its levels.

## 2. Outer stores

An [outer store](glossary.md#outer-store) maps the channels of a space to collection keys.

### 2.1 HashMap

**Rule HM-1: collection key.** The key of a channel is the bincode encoding of its sorted form ([decision 32](decision-register.md#decision-32), item A5):

```math
\mathrm{key}(c) = \mathrm{bincode}\bigl(\mathrm{sort}(c)\bigr)
```

Here $`\mathrm{sort}`$ is the normal form of `ParSortMatcher`, which is also the preimage of the store identity of the host.
The encoding never uses Protocol Buffers, because the field `locally_free` would split one channel into two keys.

The id of a data channel or a collection counter holds this key.
The encoding writes a field of the new syntax only when the field is present, and a flag bit marks it ([decision 155](decision-register.md#decision-155)).
For a `Par`, the flag is `USE_BLOCKS` (`models/src/rust/par_serde.rs:100-113`).
So a channel without the new syntax has the key bytes that `ca-canary` gives it.
The channel bytes of a produce or a consume pay for the id at the byte rate.

*Changed by the base change to `ca-canary` ([decision 155](decision-register.md#decision-155)): a field of the new syntax adds bytes only when it is present. Before, each `Par` of the channel added 8 bytes to the id ([decision 112](decision-register.md#decision-112)).*

**Rule HM-2: equal channels.** Two channels that are equal as `Par` values must have one key, so they name one collection.
The theorem `canon_respects_par_eq` (`Namespace.v:1043`) proves this rule for the key function of the model.

**Rule HM-3: order of lists.** The sorted form keeps the order of the elements of a list and of a tuple.
So `@[1, 2]` and `@[2, 1]` name two collections, as they name two channels of the host.

**Rule HM-4: names of a space.** The handle method `gensym` gives a new space name of 66 bytes, with a tail of 32 bytes.
The tail comes from the random state of the call, under the purpose byte `0x02` ([decision I-3](decision-register.md#i-3)).
The name routes to its space by rule R3, and its key follows rule HM-1.

### 2.2 Array

An Array space has a fixed number of names.
Its config holds the param `size` and the optional param `cyclic`, as rules FA-5 and FA-7 state.

**Rule AR-1: index names.** A name of an Array space is the index name $`N(\mathit{sid} \Vert \mathrm{u64\_be}(i))`$ of 42 bytes, with the index $`i`$ as its tail.
Only the allocator makes index names (rule AL-1), so a program never forges one.

**Rule AR-2: collection key.** An Array space keys, names and counts its collections as the HashMap store does, so rules HM-1 to HM-3 hold (`rholang/src/rust/interpreter/spaces/outer/array.rs:118-198`).
The data channel of the index name $`c`$ is $`D(\mathit{sid}, \mathrm{key}(c))`$.

**Rule AR-3: accepted channels.** A collection operation on an Array space accepts the channel $`c`$ only when $`c`$ is an index name of the space with $`i < \mathit{size}`$.
Every other channel fails with `NotAnIndexName` before the operation stages anything (F8, `rholang/src/rust/interpreter/spaces/outer/array.rs:139-148`).
This includes a forged channel, a name with a random tail and a name of another space.

**Rule AR-4: fixed and cyclic allocation.** A fixed Array space allocates the indices $`0, 1, \ldots, \mathit{size}-1`$ once each, in order.
A cyclic Array space allocates them in order modulo the size, so it gives each name again after $`\mathit{size}`$ allocations.
Two holders of one name then share its collection.

**Rule AR-5: no storage before use.** A collection exists from its first operation. The space preallocates nothing.

### 2.3 Vector

**Rule VE-1: index names.** A Vector space names its collections by index names, as rule AR-1 states. It has no size, and it takes no `size` param.

**Rule VE-2: collection key.** Rule AR-2 holds for a Vector space (`rholang/src/rust/interpreter/spaces/outer/vector.rs:33-94`).

**Rule VE-3: accepted channels.** A collection operation on a Vector space accepts every index name of the space and no other channel (`NotAnIndexName`, F8, `rholang/src/rust/interpreter/spaces/outer/vector.rs:44-51`).

**Rule VE-4: allocation.** A Vector space allocates the indices $`0, 1, 2, \ldots`$ once each, in order, up to $`2^{63}-1`$ names.

### 2.4 The allocator of Array and Vector spaces

**Rule AL-1: the allocator record.** The record $`A(\mathit{sid})`$ holds the next index $`n`$ in the counter format (`rholang/src/rust/interpreter/spaces/allocator.rs:221-235`).
The creation of an Array or a Vector space stages $`A(\mathit{sid}) = 0`$ after the space counter.
The record takes the random state $`\mathrm{Allocator}.\mathrm{derive}(r).\mathrm{split\_byte}(1)`$ of the factory call $`r`$ and the stored [seal](glossary.md#seal) of the creation.
A stored seal is the seal record of `ca-canary` that a stored datum or continuation carries.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the record carries the stored seal of the creation. Before, it carried the cost authority of the caller.*

**Rule AL-2: allocation.** An allocation of $`k`$ names is one job over the lock keys $`[C(\mathit{sid}), A(\mathit{sid})]`$ (`rholang/src/rust/interpreter/spaces/allocator.rs:241-254`).
It plans first, and then it takes $`A(\mathit{sid}) = n`$ and puts $`A(\mathit{sid}) = \mathit{next}`$ (`rholang/src/rust/interpreter/spaces/allocator.rs:89-133`):

| Store | Indices | Next value | Failure |
|---|---|---|---|
| Fixed Array of size $`s`$ | $`n, \ldots, n+k-1`$ | $`n+k`$ | `OutOfNames` when $`n + k > s`$ |
| Cyclic Array of size $`s`$ | $`(n+i) \bmod s`$ for $`0 \le i < k`$ | $`(n+k) \bmod s`$ | none |
| Vector | $`n, \ldots, n+k-1`$ | $`n+k`$ | `OutOfNames` when $`n + k > 2^{63}-1`$ |

**Rule AL-3: no partial allocation.** An allocation that fails stages no take and no put, so it allocates no name and leaves $`A(\mathit{sid})`$ as it was (`rholang/src/rust/interpreter/spaces/allocator.rs:237-254`).
The job first stages its [anchor](glossary.md#anchor), a consume of the config record that changes no state (section 8).
A failed allocation commits that anchor, and the error then fails the deploy (`rholang/src/rust/interpreter/spaces/generic.rs:3894-3954`, [decision 158](decision-register.md#decision-158)).
An allocation that succeeds stages its anchor and then exactly one take and one put, also for $`k = 0`$.

*Changed by the base change to `ca-canary` ([decision 158](decision-register.md#decision-158)): an allocation stages its anchor first, and a failed allocation commits it. Before, an allocation that failed staged nothing.*

**Rule AL-4: identities.** The take uses the random state $`\mathrm{Allocator}.\mathrm{derive}(r_{\mathrm{job}}).\mathrm{split\_byte}(0)`$, and the put uses $`\mathrm{split\_byte}(1)`$.
So the identities of each job are new, also when a cyclic allocator takes a value again.

**Rule AL-5: races.** Two branches that allocate from one space consume one produce of $`A(\mathit{sid})`$.
So merge check #1 sees their race, and a merge never hands one index to both branches (`NoDuplicateIndex`).
Two `new` blocks inside `use` of one Array or Vector space race in the same way (`rholang/tests/reified_merge_p5.rs:771-832`).

**Rule AL-6: other stores.** A HashMap or PathMap space has no allocator.
Its allocation job answers `Baseline`: it reads the config, commits nothing, and charges no phlo.
The reducer then draws the names as it does for every `new`.

**Rule AL-7: metering.** Each row of an allocation job charges as the host operation that it is (rule SM-8a, [decision 157](decision-register.md#decision-157)).
An allocation job runs as every space job does, in play and in rigged replay ([section 8](#8-play-and-rigged-replay)).

*Changed by [decision 89](decision-register.md#decision-89): before the merge of `4c58a925f`, an allocation reserved each read and copy before it made it ([decision 42](decision-register.md#decision-42)).*
*The reservation covered the names of its lock keys, the config and the shape of an Array space.*
*It also covered the copy and the decode of $`A(\mathit{sid})`$, each comparison, and the buffer of the indices.*

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): each row of an allocation charges as a host operation. Before, an allocation metered only its COMMs and the bytes that it stored, and it ran in native execution ([decision 47](decision-register.md#decision-47)).*

**Rule AL-8: seal.** An allocation job carries the stored seal of the caller that asks for the names.
For the handle method `gensym`, the job takes the seal of the datum of the call (`rholang/src/rust/interpreter/reified/handle.rs:338-343`).
For a `new`, the job takes the stored seal of the reducer at the `new` (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:1083-1097`).
That seal is the current seal when the reducer records seals, and it is absent otherwise (`rholang/src/rust/interpreter/reduce.rs:1812-1818`).
The allocator record that the job puts carries the seal of the job (`rholang/src/rust/interpreter/spaces/counter.rs:313-332`).

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): an allocation job carries the stored seal of its caller. Before, it took the cost authority of its caller, or the cost region of the deploy signature. The allocator record always carried an authority (P4 design B.7).*

*Amended in P9 step 2 ([verification.md, section 34.3](verification.md#343-step-2-n1-n9-the-merge-across-blocks-and-the-event-coverage)): a `new` took the authority of the process as it was.*
*That authority is empty for a root term and for a fired body, so a second allocation made a COMM that is not billable.*

### 2.5 PathMap paths and re-rooting

The PathMap store of wave W3 uses this pure layer of paths, keys and re-rooting.

**Rule PP-1: paths.** A channel of a PathMap space names a path, a list of path elements (`rholang/src/rust/interpreter/spaces/pathmap/path_codec.rs:283-288`).
When the channel $`c`$ is a plain list, its path holds the elements of $`c`$. For every other channel, the path is $`[c]`$.
A plain list is one `EList` with no remainder, empty bit sets and no other part.
So `@c` and `@[c]` name one path, and a fresh name roots a private subtree.

**Rule PP-2: keys.** The path key of a path $`p = [e_1, \ldots, e_n]`$ and the prefix key of a prefix $`q = [e_1, \ldots, e_k]`$ are these byte strings (`rholang/src/rust/interpreter/spaces/pathmap/path_codec.rs:345-349`):

```math
\mathrm{path\_key}(p) = \mathrm{seg}(e_1) \,\Vert\, \cdots \,\Vert\, \mathrm{seg}(e_n) \,\Vert\, \mathtt{0x00}
\qquad
\mathrm{prefix\_key}(q) = \mathrm{seg}(e_1) \,\Vert\, \cdots \,\Vert\, \mathrm{seg}(e_k)
```

The segments are a prefix code, and no segment starts with the terminator $`\mathtt{0x00}`$.
So the prefix order of paths is the byte-prefix order of their keys (`prefix_key_iff_prefix`):

```math
q \preceq p \iff \exists z.\; \mathrm{path\_key}(p) = \mathrm{prefix\_key}(q) \mathbin{+\!\!+} z
```

The terminator is below every tag, so the exact path is the first candidate of a receive (`candidate_order_total`).

**Rule PP-3: depth.** A channel path or a prefix with more than 64 elements fails with `PathTooDeep` (F9).
A payload entry is not a channel, so the key of an entry has no bound.

**Rule PP-4: segments.** The segment codec is byte-identical to EPM1 for every element that both codecs accept (`rholang/src/rust/interpreter/spaces/pathmap/path_codec.rs:371-373`).
An element that holds an `EPathMap` or an `EZipper` at any depth fails with `UnsupportedPathElement`.
An element outside the structural grammar takes the escape arm, which holds the Protocol Buffers bytes of the sorted `Par`.

**Rule PP-5: re-rooting.** A send on $`p`$ is a send on every prefix $`q \preceq p`$.
A receive on $`q`$ gets each argument re-rooted under the suffix $`s = p \setminus q`$ (`rholang/src/rust/interpreter/spaces/pathmap/reroot.rs:48-71`):

```math
R(\varepsilon, v) = v \qquad
R(s, \{\!|\,|\!\}) = \{\!|\, s \,|\!\} \qquad
R(s, m) = \{\!|\, s \mathbin{+\!\!+} \mathrm{elems}(e) : e \in m \,|\!\} \qquad
R(s, v) = [s_1, \ldots, s_k, v]
```

The last three rules apply only when $`s \neq \varepsilon`$.
The third rule applies to a PathMap with entries, and the fourth rule to every value that is not a PathMap.
The FIPS example holds: `@[0,1,2]!({|"hi"|})` on `@[0,1]` binds `{|[2, "hi"]|}`, and `@[0,1,2]!(42)` on `@[0,1]` binds `[2, 42]`.

**Rule PP-6: the adapter.** The adapter turns an `EPathMap` into its logical map and back (`rholang/src/rust/interpreter/spaces/pathmap/adapter.rs:257-301`).
The decode orders the paths by entry key and keeps the first entry of each key.
The encode writes each path in its canonical entry form, so $`\mathrm{decode}(\mathrm{encode}(m)) = m`$.

### 2.6 The PathMap store

The PathMap store keeps each datum on the data channel of its path ([decision 9.3](decision-register.md#decision-9-3)).
It also keeps a [path marker](glossary.md#path-marker) of the datum on the [index channel](glossary.md#index-channel) of each prefix of the path.
The [PathMap delivery](pathmap-prefix-delivery.md) explains the model, the plans and their proofs.
Phase 1 of wave W3 implements the store, the markers and the delivery plans.
Phase 2 runs the plans on the join engine and registers the PathMap families ([decision 51](decision-register.md#decision-51)).

**Rule PS-1: channels.** The data channel $`D(\mathit{sid}, \mathrm{path\_key}(p))`$ holds the records of the path $`p`$.
The index channel $`I(\mathit{sid}, \mathrm{prefix\_key}(q))`$ holds the markers and the waiters of the prefix $`q`$.
The [token](glossary.md#token) $`S(\mathit{sid})`$ is the counter of every path, and the store has no allocator (`rholang/src/rust/interpreter/spaces/outer/pathmap.rs:81-92`, `175-177`).

**Rule PS-2: keys and names.** The store keeps the rules HM-2 to HM-4.
Its collection key is the path key of rule PP-2 instead of the key of rule HM-1.
Its key check applies the rules PP-3 and PP-4 before any staging (`rholang/src/rust/interpreter/spaces/outer/pathmap.rs:159-167`).
A name that the space makes is a fresh name, so it roots a private subtree (rule PP-1).

**Rule PS-3: markers.** A stored datum $`d`$ on $`p`$ has exactly one marker on $`I(q)`$ for each prefix $`q \preceq p`$, and no other marker exists.
The marker holds the pars `[EList[tag_I, GByteArray(src(d))], EList(p∖q)]`, with the tag `[0xE0, 0x52, 0x49, 0x01]` and the source hash $`\mathrm{src}(d)`$ of $`d`$.
Its random state derives from the random state of $`d`$ under the purpose `PathMarker` and the depth of $`q`$ (`rholang/src/rust/interpreter/spaces/pathmap/markers.rs:122-148`).
Its persistence equals that of $`d`$, and it holds the seal of the record of $`d`$ (`marker_seal`, `rholang/src/rust/interpreter/spaces/pathmap/markers.rs:115-117`).

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): a marker holds the seal of the record of $`d`$. Before, it held the cost authority of that record and no cost stack (`marker_authority`).*

**Rule PS-4: vehicle.** The [vehicle](glossary.md#vehicle) of $`d`$ on $`q`$ is the marker pars of $`d`$ on $`q`$, followed by the payload of $`d`$.
It has the random state and the seal of $`d`$, and no store keeps it (`rholang/src/rust/interpreter/spaces/pathmap/markers.rs:153-167`, [decision 40](decision-register.md#decision-40), Q3).

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the vehicle has the seal of $`d`$. Before, it had the cost authority and the cost stack of $`d`$.*

**Rule PS-5: receive.** The candidates of a receive on $`q`$ are the datums under $`q`$, in path-key order, with the exact path first.
Within one path they follow the order of the discipline.
The receive takes the first candidate whose re-rooted payload its pattern binds, and it checks its guard once on that candidate ([decision 37](decision-register.md#decision-37)).
A refusal parks the receive on $`I(q)`$. The delivery COMM is on $`I(q)`$, over the marker of the datum on $`q`$ (`rholang/src/rust/interpreter/spaces/pathmap/delivery.rs:170-241`).

**Rule PS-6: send.** A send on $`p`$ offers its vehicle to the waiters of $`I(p)`$, and then to the waiters of each shorter prefix, up to $`I(\varepsilon)`$.
The first waiter whose pattern binds the re-rooted payload and whose guard admits it fires, and a refusal moves on.
Without a fire, the send stores its record on $`D(p)`$ and then its markers in depth order (`rholang/src/rust/interpreter/spaces/pathmap/delivery.rs:351-389`, `415-432`).

**Rule PS-7: retire.** A removal of a datum stages a single-channel `K_retire` on $`D(p)`$.
It then stages one on each marker of the datum, except the marker of the delivery COMM (`rholang/src/rust/interpreter/spaces/pathmap/delivery.rs:478-487`).

**Rule PS-8: peeks.** A peek COMM removes only the marker of the datum on the prefix of the receive ([decision 45](decision-register.md#decision-45), Rule E).
The second send then offers the datum to the waiters of its path and its prefixes, the most specific first.
A fire of a waiter that does not peek spends the datum by rule PS-7.
Without such a fire, the second send restores the marker with its identity.

At the fire cap, the transaction stores the marker again before its commit (open item O-2).
The settle job then carries only the offer of the datum.

**Rule PS-9: token.** Every operation of an ordered discipline bumps the token, and a re-issued persistent operation keeps its first-round order ([decision 31](decision-register.md#decision-31), [decision 43](decision-register.md#decision-43)).
On a bag or a set, every operation that changes the state bumps the token, and every order is 0.
A peek of a bag or a set bumps the token only when its second send changes the state ([decision 51](decision-register.md#decision-51)).

**Rule PS-10: merges.** A new datum on $`p`$ and a new waiter on a prefix $`q \preceq p`$ meet on $`I(q)`$, so merge check #2 sees the contact.
Two branches that change one PathMap space race on its token under merge check #1 (`pathmap_token_race`, headline 15 of `CounterConflict.v`).

### 2.7 HashSet

A HashSet space is the default space restricted to empty messages (FIPS 213-215, [decision 73](decision-register.md#decision-73)).
Each of its collections holds [units](glossary.md#unit): records whose payload is empty.
The HashSet store implements this restriction (`rholang/src/rust/interpreter/spaces/outer/hashset.rs:38-78`).

**Rule HS-1: keys and names.** The HashSet store keeps the rules HM-1 to HM-4 of the HashMap store.
It keys a channel, makes the data and counter channels, and draws the names of `gensym` as the HashMap store does.
It changes none of these rules.

**Rule HS-2: sends.** A send to a HashSet collection carries the empty payload: `x!()`, or the handle call `S!?("produce", c, [])`.
A send with any value, `x!(Nil)` included, must abort the deploy with `PayloadNotEmpty` before any staging.
The named params of the discipline still apply, for example `priority` on `hashset:priorityqueue`.

**Rule HS-3: receives.** Every bind on a HashSet collection has the empty pattern list: `for ( <- x)`.
A pattern, a binder or a remainder must abort the deploy with `PatternNotEmpty` before any staging.
The arrows `<-`, `<=` and `<<-` keep their meaning.
A bind has no variable, so a `where` guard can name only the variables around the receive.

**Rule HS-4: joins.** A join of empty binds on collections of one HashSet space runs in the join engine of section [3.8](#38-joins).
A join across spaces must abort with `CrossSpaceJoin`.

**Rule HS-5: inner collections.** An empty pattern list matches exactly the empty payload, so every waiter matches every unit.
The discipline then orders the units and the waiters as in every other store:

- `set` keeps one unit class for each channel: two adds and one take leave the collection empty.
- `bag` counts the units, `cell` holds one unit (`CellOccupied`), and `queue`, `stack` and `priorityqueue` take their head unit.

**Rule HS-6: qualifier.** Every HashSet space has the qualifier `"seq"` (rule [QF-4](#41-default)), so the Seq rules of section [4.3](#43-seq) apply.
A receive of an absent unit waits for the rest of the deploy.
So a process never observes that a unit is absent (SQ-6 (d) of the P7 design).

**Rule HS-7: families.** The six HashSet families have the indices 26 to 31 and the body references 226 to 231.
Their factories take the params of their discipline only (Table 1a), after the qualifier `"seq"`.

The checks of HS-2 and HS-3 are hooks of the outer store.
They run after the key check and before the params, in the driver and in the join engine (`rholang/src/rust/interpreter/spaces/generic.rs:3840-3846`, `rholang/src/rust/interpreter/spaces/join.rs:354-404`).
Each check charges nothing ([decision 89](decision-register.md#decision-89)).
Headline `hashset_unit_rules` of `HashMapStore.v` proves the unit rules.

*Changed by [decision 89](decision-register.md#decision-89): each check reserved one operation on the meter of the job before the merge of `4c58a925f`.*

## 3. Inner collections

An [inner collection](glossary.md#inner-collection) decides the order in which the entries of a collection interact.
Table 9a gives, for each inner collection, the rules of six aspects: the order, equal records, peeks, persistence, errors and limits, and the factory.
Table 9 of [section 7](#7-conformance) maps each rule to its theorems and its named tests.

*Table 9a. The rules of each inner collection, by aspect.*

| Collection | Order | Equal records | Peeks | Persistence | Errors and limits | Factory |
|---|---|---|---|---|---|---|
| Queue | QD-1, QD-2, QD-3, QD-7 | OC-3: each entry has its own order | QD-4: the re-store | QD-4, QD-5, QD-9 | QD-8, OC-4 | FA-4: no param |
| Bag | BG-1, BG-2, BG-3 | BG-4: a multiset | BG-5, BG-6 | BG-4: a persistent record stays; BG-7 | RQ-2, BG-8 | FA-4: no param |
| Set | ST-4, ST-6 | ST-1, ST-2, ST-3, ST-5: one class for each value | ST-7 | ST-5, ST-6: a persistent member stays; ST-9 | ST-9, ST-10 | FA-4: no param |
| Cell | CL-2 | CL-1: one record and one waiter | CL-4 | CL-5 | CL-1, OC-4 | FA-4: no param |
| Stack | SK-1, SK-2, SK-7 | OC-3 | SK-4 | SK-2, SK-6 | RQ-2, OC-4 | FA-4: no param |
| Priority queue | PQ-1, PQ-2, PQ-4, PQ-5, PQ-6 | OC-3 | PQ-7 | PQ-10 | PQ-9, OC-4 | FA-4, FA-5: `priorities` |
| VectorDB | VD-4, VD-5, VD-6, VD-7 | VD-2, VD-12: each record, up to the capacity | VD-9 | VD-8 | VD-3, VD-12 | VD-1 |

Table 9b names the executed examples of each aspect, and [chapter 21](../../rholang/21-reified-spaces.md#inner-collections) shows each one.
Each example runs as the test `example_NAME` of `rholang/tests/reified_examples_execute.rs`, where `NAME` is the example name with `_` for `-`.

*Table 9b. The examples of each inner collection, by aspect.*

| Collection | Order | Equal records, peeks and persistence | Errors and limits | Factory |
|---|---|---|---|---|
| Queue | [`queue-fifo`](../../../examples/reified_rspaces/queue_fifo.rho) | [`queue-peeks-and-persistence`](../../../examples/reified_rspaces/queue_peeks_and_persistence.rho) | [`queue-rejects-a-send-param`](../../../examples/reified_rspaces/queue_rejects_a_send_param.rho) | [`queue-fifo`](../../../examples/reified_rspaces/queue_fifo.rho): no param; [`factory-rejects-an-unknown-param`](../../../examples/reified_rspaces/factory_rejects_an_unknown_param.rho): `capacity` |
| Bag | [`bag-basics`](../../../examples/reified_rspaces/bag_basics.rho) | [`bag-peeks-and-persistence`](../../../examples/reified_rspaces/bag_peeks_and_persistence.rho) | [`bag-rejects-a-query`](../../../examples/reified_rspaces/bag_rejects_a_query.rho) | [`bag-basics`](../../../examples/reified_rspaces/bag_basics.rho): no param |
| Set | [`set-idempotent`](../../../examples/reified_rspaces/set_idempotent.rho) | [`set-idempotent`](../../../examples/reified_rspaces/set_idempotent.rho), [`set-peeks-and-persistence`](../../../examples/reified_rspaces/set_peeks_and_persistence.rho) | [`set-rejects-a-send-param`](../../../examples/reified_rspaces/set_rejects_a_send_param.rho) | [`set-idempotent`](../../../examples/reified_rspaces/set_idempotent.rho): no param |
| Cell | [`cell-exactly-once`](../../../examples/reified_rspaces/cell_exactly_once.rho) | [`cell-occupied`](../../../examples/reified_rspaces/cell_occupied.rho), [`cell-peeks-and-persistence`](../../../examples/reified_rspaces/cell_peeks_and_persistence.rho) | [`cell-occupied`](../../../examples/reified_rspaces/cell_occupied.rho) | [`cell-exactly-once`](../../../examples/reified_rspaces/cell_exactly_once.rho): no param |
| Stack | [`stack-lifo`](../../../examples/reified_rspaces/stack_lifo.rho) | [`stack-peeks-and-persistence`](../../../examples/reified_rspaces/stack_peeks_and_persistence.rho) | [`stack-rejects-a-query`](../../../examples/reified_rspaces/stack_rejects_a_query.rho) | [`stack-lifo`](../../../examples/reified_rspaces/stack_lifo.rho): no param |
| Priority queue | [`priority-queue`](../../../examples/reified_rspaces/priority_queue.rho) | [`priority-queue-peeks-and-persistence`](../../../examples/reified_rspaces/priority_queue_peeks_and_persistence.rho) | [`priority-queue-rejects-a-level`](../../../examples/reified_rspaces/priority_queue_rejects_a_level.rho) | [`priority-queue-peeks-and-persistence`](../../../examples/reified_rspaces/priority_queue_peeks_and_persistence.rho): `priorities=2`; [`priority-queue-rejects-a-level`](../../../examples/reified_rspaces/priority_queue_rejects_a_level.rho): `priorities=3` |
| VectorDB | [`vectordb-queries`](../../../examples/reified_rspaces/vectordb_queries.rho), [`vectordb-list-scores`](../../../examples/reified_rspaces/vectordb_list_scores.rho) | [`vectordb-peeks-and-persistence`](../../../examples/reified_rspaces/vectordb_peeks_and_persistence.rho) | [`vectordb-dimension-mismatch`](../../../examples/reified_rspaces/vectordb_dimension_mismatch.rho), [`vectordb-capacity-exceeded`](../../../examples/reified_rspaces/vectordb_capacity_exceeded.rho) | [`vectordb-queries`](../../../examples/reified_rspaces/vectordb_queries.rho): `capacity`, `dimensions`; [`vectordb-peeks-and-persistence`](../../../examples/reified_rspaces/vectordb_peeks_and_persistence.rho): `metric` |

### 3.0 Ordered collections

An ordered collection gives each entry an order, and the order decides which entries interact.
The queue of P4 is an ordered collection, and so are the stack, the cell, and the priority queue of P5.

**Rule OC-1: every operation bumps.** Every operation on an ordered collection consumes the collection counter with the value $`v`$ and produces it again with the value $`v + 1`$ ([decision 31](decision-register.md#decision-31)).
The operation takes the order $`v`$.
The rule covers a peek and a fire that changes no state too.
The counter consume must be a COMM without peeks, so that merge check 1 sees it.

**Rule OC-2: first operation.** The first operation on a collection finds no counter.
It consumes the space counter with the value $`m`$ and produces it again with $`m + 1`$.
It then creates the collection counter with the value 1, and it takes the order 0.

**Rule OC-3: fresh orders.** By rules OC-1 and OC-2, each operation on a collection has an order that no earlier operation on it had.
So the entries of a collection have distinct orders.

**Rule OC-4: limits.** When the counter that an operation consumes has the value $`2^{63} - 1`$, the operation must abort the deploy with `CounterOverflow`.
A collection with two counter records, or with a persistent counter record, is `Inconsistent`, and the operation must abort.

**Rule OC-5: races and chains.** Two branches that both operate on one collection consume one counter produce, so merge check 1 must report a race.
Two branches whose first operations open collections of one space race on the space counter in the same way.
Two deploys of one block that operate on one collection form one chain, so a rejection removes both.
This holds for every family with a counter: the queue, the stack and the cell, also in Array and Vector spaces (`shared_collection_race`, `CounterConflict.v:891`).

**Rule OC-6: serializable merges.** When merge check 1 finds no race, the merged state must equal the state of a serial run of the two branches.

Without the bump of a read, two branches could make a [write skew](glossary.md#write-skew) [[BBG95](#ref-bbg95)].
Let branch A peek the queue `q1` and dequeue `q2`, while branch B peeks `q2` and dequeues `q1`.
The branches consume different records, so no check fires without the counters.
But no serial order of the branches gives both peeks, so the merge would accept a result that no serial run gives.
Rule OC-1 makes both branches race on the counters instead, and section [N3 of the design](design.md#n3-counters) shows the merge flow.

Without the bump of a removal, two branches could merge [crossed stacks](glossary.md#crossed-stacks).
Let the stacks `a` and `b` hold 10 and 20.
Branch A pushes 1 onto `a` and pops `b`, and branch B pushes 2 onto `b` and pops `a`.
The pushes bump different counters and the pops take different records, so no check fires when a pop bumps no counter.

In the merge A pops 20 and B pops 10.
But after A, B pops 1, and after B, A pops 2, so no serial order gives the merged pops.
Rule OC-1 makes both branches race on both counters instead (`crossed_stacks_without_removal_counters_fabricate`, `CounterConflict.v:2580`).

### 3.1 Queue

A queue is an ordered collection with [head-only matching](glossary.md#head-only-matching) on both sides ([decision 11](decision-register.md#decision-11)).
The rules use the state $`(R, W)`$ of one queue collection and the order $`o`$ of the operation.

**Rule QD-1: head.** The head of a side is its entry with the least order.
Two entries with one order compare by their bincode bytes, so the head is a function of the set of entries:

```math
\mathrm{head}(X) = \operatorname*{arg\,min}_{(o,\, e) \,\in\, X} \bigl(o,\ \mathrm{bincode}(e)\bigr)
```

**Rule QD-2: tail.** An incoming entry joins the tail of its own side.
So it meets the other side only when its own side is empty.
A re-issued persistent entry keeps its place instead, by rule QD-9.

**Rule QD-3: head-only matching.** A produce meets only the head waiter, and a consume meets only the head record.
A head that does not match blocks every entry behind it, also when an entry behind it would match.

**Rule QD-4: survivors of a fire.** After each fire, Table 6 decides whether the incoming entry is spent and whether the partner stays in the collection.

*Table 6. The incoming entry and the partner after one fire.*

| Operation | The incoming entry is spent when | The partner stays when |
|---|---|---|
| A produce of the datum $`d`$ fires the head waiter $`w`$ | $`d`$ is not persistent and $`w`$ does not peek | $`w`$ is persistent |
| A consume with the waiter $`w`$ fires with the head record $`d`$ | $`w`$ is not persistent | $`d`$ is persistent, or $`w`$ peeks |

A head record that stays because $`w`$ peeks stays by a [re-store](glossary.md#re-store) ([decision 45](decision-register.md#decision-45), Rule E).
The COMM of the peek removes the non-persistent record, as a host COMM removes a peeked datum.
The same transaction then stores the same record again, with the same bytes, envelope and order.
So the record keeps its place at the head, and the events equal those of the host program, whose reducer sends the peeked datum again.
The re-store keeps the bytes and the seal of the record, charges as `produce_peeks` restores a datum, and bumps no counter (`rholang/src/rust/interpreter/spaces/generic.rs:1856-1864`).
A persistent record is never removed, so a peek of it stores nothing again.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the re-store keeps the seal of the record, and its row charges as a host re-store. Before, it registered the cost authority of the record.*

**Rule QD-5: rounds.** After a fire, the operation takes one of three steps:

- When the incoming entry is spent, the operation ends.
- When the incoming entry survives and the partner stays, the pair is divergent. The operation commits, and it then [re-issues](glossary.md#re-issue) itself as a new space job. A persistent operation keeps the order of its first round (rule QD-9).
- When the incoming entry survives and the partner left, the incoming entry meets the next head of the other side in the same transaction. After 64 fires in one transaction, the operation commits and re-issues itself ([decision I-21](decision-register.md#i-21)).

A produce that fires a peek waiter therefore offers its datum to the next head waiter ([decision 30](decision-register.md#decision-30)).
A persistent consume drains the records from the head, one record in each round.
An incoming entry that survives every fire and then meets no matching head stays in the collection, at the tail of its side.

**Reference algorithm.** An implementation must stage the same operations, in the same order, as this algorithm.
It writes $`\mathrm{fire}`$ for a staged COMM, $`\mathrm{store}`$ for a stored record, and $`\mathrm{park}`$ for a parked waiter.

```text
QUEUE-PRODUCE(R, W, d, o, kept):              ▷ the datum d with the order o; kept: QD-9
  if kept: at_head ← R = ∅ or o < ord(head(R))   ▷ QD-9: a re-entry at its place
  else:    at_head ← R = ∅                       ▷ QD-2: d joins the tail
  if not at_head: store (o, d), stop
  fired ← 0
  loop:
    if W = ∅: store (o, d), stop
    (o_w, w) ← head(W)                        ▷ QD-1
    if not match(w, d): store (o, d), stop    ▷ QD-3: the head blocks
    fire (d, w); fired ← fired + 1
    spent ← not persistent(d) and not peek(w)
    stays ← persistent(w)
    if not stays: W ← W \ {(o_w, w)}
    if spent: stop
    if stays: re-issue the produce, stop      ▷ a divergent pair (A10)
    if fired = 64: re-issue the produce, stop ▷ I-21
                                              ▷ a re-issue keeps o when d is persistent (QD-9)

QUEUE-CONSUME(R, W, w, o, kept):              ▷ the waiter w with the order o; kept: QD-9
  if kept: at_head ← W = ∅ or o < ord(head(W))
  else:    at_head ← W = ∅                    ▷ QD-2
  if not at_head: park (o, w), stop
  fired ← 0
  loop:
    if R = ∅: park (o, w), stop
    (o_d, d) ← head(R)
    if not match(w, d): park (o, w), stop
    fire (d, w); fired ← fired + 1
    if peek(w) and not persistent(d): store (o_d, d)   ▷ QD-4: the re-store (decision 45)
    spent ← not persistent(w)
    stays ← persistent(d) or peek(w)
    if not stays: R ← R \ {(o_d, d)}
    if spent: stop
    if stays: re-issue the consume, stop
    if fired = 64: re-issue the consume, stop ▷ a re-issue keeps o when w is persistent (QD-9)
```

Each operation stages its counter bump (rule OC-1) before its first step, and it commits once.
A re-issued operation is a new operation, so it bumps the counter again.
A re-issued persistent operation keeps the order of its first round.
Every other operation takes the value of its bump as its order (rule QD-9).

**Rule QD-6: invariant.** At the end of each completed deploy, no head pair is left that could fire:

```math
\mathrm{INV}(R, W) \iff R = \emptyset \;\lor\; W = \emptyset \;\lor\; \neg\, \mathrm{match}\bigl(\mathrm{head}(W),\ \mathrm{head}(R)\bigr)
```

Inside a deploy, a re-issued persistent entry can be in flight between two rounds.
Let $`F`$ be the set of these entries, each with its kept order and its side $`X_f`$.
After each committed transaction, a head pair can match only while an entry in flight precedes the head of its side:

```math
\mathrm{SHADOW}(R, W, F) \iff \mathrm{INV}(R, W) \;\lor\; \exists f \in F.\ \mathit{ord}(f) < \mathit{ord}\bigl(\mathrm{head}(X_f)\bigr)
```

A completed deploy has no entry in flight, because each re-issue runs in the same deploy, and a failed deploy is reverted.
With $`F = \emptyset`$, the rule $`\mathrm{SHADOW}`$ is $`\mathrm{INV}`$.

**Rule QD-7: first in, first out.** Records leave a queue in the order of their arrival, and waiters fire in the order of their arrival.
The arrival of a re-issued persistent entry is its first round, so the entry takes that place again when it re-enters (rule QD-9).

**Rule QD-8: joins, params, and queries.** A join that reads a queue collection follows [section 3.8](#38-joins), since P5 wave W3 retired `OrderedJoinUnsupported` ([decision 29](decision-register.md#decision-29)).
A send with named params to a queue collection must abort with `UnknownParam`, because the discipline has no send param.
A receive with a query must abort with `QuerySpecUnsupported`.

**Rule QD-9: re-entry.** A re-issued persistent operation keeps the order $`o`$ of its first round ([decision 43](decision-register.md#decision-43)).
So its record, its identity, and its place are the same in every round.
Each of its rounds bumps the counter (rule OC-1).
It is at the head of its side exactly when the side is empty or $`o`$ is less than the order of the head.
Otherwise it is stored or parked at its place, and it fires nothing.

A stored entry with the order $`o`$ makes the state `Inconsistent`, and so does an order $`o`$ that is not below the counter.
A re-issued operation that is not persistent takes the value of its new bump as its order, as a new operation does.

**Example.** This program creates a queue space and uses the collection of `@"jobs"` in a `use` block.

```rholang
new hmq(`rho:space:hashmap:queue`) in { for (space <- hmq!?("default")) { use space { @"jobs"!(1) | for (@x <- @"jobs") { Nil } } } }
```

The send and the receive run in parallel, so either one can reach the collection first.
Racing play runs one of these orders, and the event log of play records it ([decision 92](decision-register.md#decision-92)).
[Rigged replay](glossary.md#rigged-replay) follows the [rigged log](glossary.md#rigged-log), the event log of play, so it runs the same order (section 8).
Table 7 shows both schedules, and both end with the same fire and an empty collection.

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the event log of play records the order, and rigged replay follows it. Before, the journal recorded the order, and replay followed the journal.*

*Table 7. The two schedules of the example.*

| Schedule | First operation | Second operation | End state |
|---|---|---|---|
| The send first | Order 0: $`R = \emptyset`$ and $`W = \emptyset`$, so the record of the datum 1 is stored with the order 0. | Order 1: the head record matches, and the fire binds `x` to 1. | $`R = \emptyset`$, $`W = \emptyset`$, counter 2 |
| The receive first | Order 0: $`R = \emptyset`$, so the waiter is parked with the order 0. | Order 1: the head waiter matches, and the fire binds `x` to 1. | $`R = \emptyset`$, $`W = \emptyset`$, counter 2 |

Figure 1 shows the states of one queue collection and the transitions between them. A note of the figure gives the differences of the stack, the cell and the priority queue.

![States of one collection with head-only matching as a state machine, drawn for the queue. A collection starts unopened. Its first operation consumes the space counter S(sid) and produces it again, opens S(sid, k) = 1, and takes the order 0. The open collection is in one of four states: Empty with R and W empty, Records queued with R not empty, Waiters queued with W not empty, and Blocked with both sides not empty, where the head waiter does not match the head record and no fresh operation leaves the state, while a re-entry ahead of a head can fire. A send without a waiter stores the record, and a receive without a record parks the waiter. A receive that fires with the head record removes it, or keeps it: a peek stores it again in the same transaction (decision 45), and a persistent record stays. A receive that does not match the head record parks the waiter and blocks. A persistent receive drains every record and then parks. A send that fires the head waiter removes it unless it is persistent. A datum that survives every fire, after a peek waiter or as a send !!, is stored when no waiter matches. A note gives the rules: every operation bumps S(sid, k) from v to v + 1 and takes the order v, a re-issued persistent operation keeps the order of its first round and re-enters at its place, the head of a side is the least (ord, bincode), the re-offer, the re-store of a peeked record, the drain, the re-issue of a divergent pair after one round, the re-issue of any chain after 64 fires, and the invariant INV at the end of every deploy. A second note gives the joins of P5 wave W3: a collection that a join waiter holds runs on the join engine, the join waiter fires only as the head waiter of each of its queue collections, m binds on one collection see its first m records, and the cascade fires a matching pair of heads that a fire exposes, in the same transaction. A third note gives the other head-only collections of P5 wave W2: the head of each side of a stack is its greatest (ord, bincode), and the stack settles before and after each plan and in a settle job, so records and waiters leave in LIFO order; a cell holds one record and one waiter, and a store or a park on a full side fails with CellOccupied; a priority queue keeps its records in levels and its waiters in lanes, each one FIFO and head-only, the unrestricted lane sees the heads of all levels in ascending level order, a send offers its datum to the older of two lane heads first, and the settle fires the oldest fireable lane head first.](diagrams/05-head-only-queue.svg)

*Figure 1. Source: [diagrams/05-head-only-queue.puml](diagrams/05-head-only-queue.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

### 3.2 Bag

A bag collection is a multiset on both sides.
The scan driver plans its operations (`rholang/src/rust/interpreter/spaces/disciplines/scan.rs:209-252`, `rholang/src/rust/interpreter/spaces/disciplines/scan.rs:265-356`), and `BagDiscipline` uses it (`rholang/src/rust/interpreter/spaces/disciplines/bag.rs:38-111`).

**Rule BG-1: pick order.** The driver visits the records and the waiters of a collection in the pick order of the operation ([decision 102](decision-register.md#decision-102)).
Play shuffles the canonical order of DR-75 once for each search, and replay puts first the candidates that the recorded row names.
The canonical order sorts by the hash of the source produce or consume of each entry, then by digest inside a run of equal hashes. It depends on the entry set only.

**Rule BG-2: receive.** A receive takes the first record in its pick order whose payload its pattern binds.
It checks its `where` guard once, on that record, and a refusal parks the receive, whatever the later records ([decision 37](decision-register.md#decision-37)).

**Rule BG-3: send.** A send fires the first waiter in its pick order whose pattern binds the datum and whose guard admits it.
A guard refusal moves the send to the next waiter ([decision 37](decision-register.md#decision-37)).

**Rule BG-4: multiset.** A store adds one record. A fire removes the one record that it binds, unless the record is persistent. Equal sends store equal records.
For a record key $`j`$ and an operation $`o`$ on the records $`R`$:

```math
\#_j(o(R)) + \mathrm{taken}(o, R, j) = \#_j(R) + \mathrm{added}(o, j)
```

Here $`\#_j(R)`$ is the number of records with the key $`j`$ in $`R`$, and $`\mathrm{added}(o, j)`$ is 1 for a store of $`j`$.
$`\mathrm{taken}(o, R, j)`$ is 1 for a fire that binds a non-persistent record $`j`$ of $`R`$.

**Rule BG-5: peeks.** A peek fire removes a non-persistent record, as the host COMM does ([decision 45](decision-register.md#decision-45), Rule E).
The same operation sends the record again: the record is offered to the waiters first, and it is stored when no waiter takes it.
The second send has the identity of the record, and the record keeps its bytes and its seal (`rholang/src/rust/interpreter/spaces/disciplines/scan.rs:833-868`).

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the record of the second send keeps its seal. Before, the second send registered the cost authority of the record.*

**Rule BG-6: peek waiters.** A send that fires a peek waiter keeps its datum in flight and offers it to the next waiter ([decision 30](decision-register.md#decision-30)).

**Rule BG-7: no counter.** A bag has no counter. Every record and every waiter has the order 0, so a re-issued element keeps its record and its identity ([decision 43](decision-register.md#decision-43)).
So two branches that write one bag merge, as on a host channel (`rholang/tests/reified_merge_p5.rs:541-596`).

**Rule BG-8: bounds.** One transaction makes at most `FIRE_ROUND_CAP` fires, the fires of a peek re-store included ([decision I-21](decision-register.md#i-21)).
A divergent pair or the cap re-issues the element in flight.

*Changed by [decision 89](decision-register.md#decision-89): before the merge of `4c58a925f`, every read and copy was reserved before it was made ([decision 42](decision-register.md#decision-42)).*

### 3.3 Cell

A cell collection holds at most one record and at most one waiting continuation (F15).
The family `hashmap:cell` runs `CellDiscipline` (`rholang/src/rust/interpreter/spaces/disciplines/cell.rs:59-86`) on the head driver of the engine.

**Rule CL-1: capacity.** A store or a park on a full side fails with `CellOccupied` before the plan stages it (`rholang/src/rust/interpreter/spaces/generic.rs:1640-1649`).
The check runs after the bump of the counter, and after a fire that leaves the element of the operation in flight.
So the job commits its anchor, the bump and that fire, and the error then fails the deploy (`rholang/src/rust/interpreter/spaces/generic.rs:72-76`, [decision 158](decision-register.md#decision-158)).

*Changed by the base change to `ca-canary` ([decision 158](decision-register.md#decision-158)): the job commits what it staged before the error. Before, the job dropped the transaction, so the failed operation logged no event, bumped no counter, and made no legacy charge.*

**Rule CL-2: both sides meet.** A fresh send always meets the waiting continuation of the cell, and a fresh receive always meets the record of the cell.
Only an element that does not fire is stored or parked, so a receive can fire the record while the waiter slot is full.

**Rule CL-3: counter.** Every operation that commits bumps the counter of the collection once ([decision 31](decision-register.md#decision-31)).
Two branches that operate on one cell race under merge check #1, so a merge never puts two records into one cell.
A cell operation that fails with `CellOccupied` fails its deploy, and the merge leaves a failed deploy out (`rholang/tests/reified_merge_p5.rs:600-648`).

**Rule CL-4: peeks.** A consume-side peek removes a non-persistent record, and the same transaction stores the record again with its identity (Rule E).
The fire left the record slot empty, so the re-store is never `CellOccupied`.
A produce-side peek waiter keeps the datum in flight. The datum is then stored, or the operation fails with `CellOccupied` when the record slot is full.

**Rule CL-5: re-entry.** A re-issued persistent element keeps its first-round order and identity ([decision 43](decision-register.md#decision-43)).
It re-enters as a fresh element, so an older entry on its side does not hold it back.

### 3.4 Stack

A stack collection is head-only on both sides, and its head is the entry with the greatest order.
The family `hashmap:stack` runs `StackDiscipline` (`rholang/src/rust/interpreter/spaces/disciplines/stack.rs:69-135`) on the head driver and the settle loop.

**Rule SK-1: head.** The head of each side is the entry with the greatest pair (ord, bincode bytes).
Only the head record and the head waiter interact, and a head that does not match blocks the side ([decision 11](decision-register.md#decision-11)).

**Rule SK-2: entries.** A fresh element always reaches the top of its side.
A re-issued persistent element keeps its first-round order, and it precedes the top only when that order is greater ([decision 43](decision-register.md#decision-43)).
So it re-enters at its LIFO place.

**Rule SK-3: settle.** A fire can expose an older pair of a record and a waiter below the tops.
So the stack settles before and after each plan, and in a settle job (`rholang/src/rust/interpreter/spaces/settle.rs:388-512`).
The settle fires the top pair. It lifts a stored record that is not persistent with a consume of `K_lift`, and it offers the record again with its own identity.

**Rule SK-4: peeks in a settle.** A record that a peek waiter did not spend stays in flight, and it lands at its order when the settle ends (Rule E).

**Rule SK-5: fire count.** One transaction makes at most `FIRE_ROUND_CAP` fires, its settles included ([decision I-21](decision-register.md#i-21)).
The settle before the plan, the plan and the settle after it count on one count of the transaction (`rholang/src/rust/interpreter/spaces/generic.rs:2587-2600`).
A plan whose transaction is full after the settle before it stages nothing, and its operation re-issues.

**Rule SK-6: re-issues.** At the cap or at a divergent pair, the settle before the plan re-issues the operation, which it has not inserted yet.
The settle after the plan and a settle job re-issue a settle job, because the element of the operation is spent, stored or parked.

**Rule SK-7: order.** Records and waiters leave in LIFO order, and no record and waiter pair matches when a transaction ends (`stack_lifo`, `stack_produce_preserves_inv`).

### 3.5 Set

A set collection is a bag whose records form classes of equal payloads.
The family `hashmap:set` runs `SetDiscipline` on the scan driver of the bag (`rholang/src/rust/interpreter/spaces/disciplines/set.rs:81-174`).

**Rule ST-1: key.** The class key of a payload $`p_1 \dots p_n`$ is the F5 key

```math
\mathrm{key}(p_1 \dots p_n) = \mathrm{u64}(n) \,\Vert\, \mathrm{u64}(\ell_1) \,\Vert\, b_1 \,\Vert\, \cdots \,\Vert\, \mathrm{u64}(\ell_n) \,\Vert\, b_n
```

Here $`b_i`$ is the bincode of the sorted $`p_i`$, and $`\ell_i`$ is the length of $`b_i`$ (`rholang/src/rust/interpreter/spaces/disciplines/set.rs:203-255`).
$`\mathrm{u64}`$ gives the 8 big-endian bytes of a length.
The key never includes the random state or the seal of a record (`rholang/src/rust/interpreter/spaces/disciplines/set.rs:176-199`).

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): a record carries a seal. Before, the key left out the authority and the cost stack of a record.*

**Rule ST-2: classes.** Two records are in one class exactly when their keys are equal.
The keys are equal exactly when the sorted elements of the payloads are equal (`set_key_injective`).

**Rule ST-3: store and view.** The store keeps every record of a set, also equal ones.
The view of the records has one representative for each class: its first member in the canonical order of DR-75 ([decision 41](decision-register.md#decision-41)).

**Rule ST-4: receive.** A receive takes the first record in pick order whose payload its pattern binds.
The receive checks its guard once, on the first member of the class of that record in DR-75 order.
A refusal parks it ([decision 37](decision-register.md#decision-37)).

**Rule ST-5: class fire.** A receive that does not peek fires one consume over $`[D]`$ with the first member of the class in DR-75 order.
RETIRE-CLASS retires each other non-persistent member in DR-75 order by a `K_retire` continuation (`fire_class` and `retire_class` in `spaces/disciplines/scan.rs`).

**Rule ST-6: send and retire.** A send fires the first waiter in pick order whose pattern binds the datum and whose guard admits it.
After each fire of a waiter that does not peek, the send retires the non-persistent stored members of the class of its datum.
Each retire is a single-channel COMM of a `K_retire` continuation, in canonical order (`rholang/src/rust/interpreter/spaces/disciplines/scan.rs:873-954`).
A retire is never dispatched, and it is not a fire round of the transaction.

**Rule ST-7: peeks.** A peek binds the record of its pick alone, on $`[D]`$, and its fire removes that record when it is not persistent ([decision 102](decision-register.md#decision-102)).
The same operation sends the record again (Rule E, [decision 45](decision-register.md#decision-45)), and a peek retires nothing.
A fire that does not peek binds the first member of the class in DR-75 order ([decision 119](decision-register.md#decision-119)).
When the second send fires a waiter that does not peek, that fire retires the class (`rholang/src/rust/interpreter/spaces/disciplines/scan.rs:489-561`).

**Rule ST-8: membership.** The driver compares the hashes of two keys first, and it compares the full keys only when the hashes are equal (DR-90).
So a hash collision never joins two classes (`rholang/src/rust/interpreter/spaces/disciplines/scan.rs:958-968`).

**Rule ST-9: no counter.** A set has no counter, no params, no query and no capacity.
Two waiters are equal only when their bytes are equal (F14). Every order is 0, so a re-issued element keeps its identity ([decision 43](decision-register.md#decision-43)).
A park always adds its waiter, also when the side holds a waiter with the same bytes (`rspace++/src/rspace/hot_store.rs:514-519`, `park_always_adds`, `ContinuationCollection.v:352`).
A fire removes one copy of its waiter (`fire_remove_one_copy`, `ContinuationCollection.v:307`).

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): a park always adds its waiter, because `ca-canary` keeps byte-identical continuations (commit `c9a4c3245`). Before, a byte-identical receive parked nothing new (`park_byte_identity_idempotent`).*

Without a counter, the merges of a set follow the merge checks of its records.
Writes to one set merge, and the merged view is the view of each serial order (F25).
Two branches that each retire one stored member of a set race in merge check 1 on the produce of that member (F24).

**Rule ST-10: every payload has a key.** The set key sorts each element of the payload as the host sorts it, with no meter and no depth limit of its own (`rholang/src/rust/interpreter/spaces/disciplines/set.rs:184-210`).
So a set stores every record, and each class operation computes the key of each member that it reaches.
Only an element that does not encode, or a length above `u64::MAX`, fails, and it fails as `Inconsistent`.
The host bounds the depth of every stored term at `MAX_NESTING_DEPTH`, 128 levels of `Par` (`check_nesting`, `rholang/src/rust/interpreter/nesting.rs:12-22`).
A set send of a deeper payload fails with `NestingLimitExceeded` at the charge of its first row, so it logs and stores nothing.

The test `space_set_discipline_deep_term_is_a_member` stores and retires a payload of 128 levels.

*Changed by [decision 89](decision-register.md#decision-89): before the merge of `4c58a925f`, a metered job stored only a record whose key existed under its metering.*
*The metered sorter rejected a term deeper than 256 levels with `HostWorkRejected`, and DR-131 removed that limit with host work.*

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the nesting check of the host bounds every stored term at 128 levels. The two lines above describe the old base. Before, a set stored a payload of any depth, and the test used a payload 260 levels deep.*

The class law of a class fire (`set_consume_retires_class`) is

```math
\#_s(R \setminus C) = \begin{cases} 0 & \text{if } \mathrm{key}(s) = \mathrm{key}(k) \text{ and } s \text{ is not persistent} \\ \#_s(R) & \text{otherwise} \end{cases}
```

Here $`R`$ is the stored records, $`k`$ is the representative, and $`C`$ is the set of members that the fire removes.
$`\#_s(R)`$ is the number of records with the source $`s`$ in $`R`$.

### 3.6 Priority queue

A priority-queue collection keeps its records in levels and its waiting continuations in lanes ([decision 38](decision-register.md#decision-38)).
The family `hashmap:priorityqueue` runs `PriorityQueueDiscipline` on the head driver and the settle loop (`rholang/src/rust/interpreter/spaces/disciplines/priority_queue.rs:169-299`).

**Rule PQ-1: levels.** A send with `priority = p` puts its datum in the level $`p`$.
A send without a priority puts its datum in the unprioritized level, which comes after every priority level (F6, `rholang/src/rust/interpreter/spaces/disciplines/lanes.rs:7-44`).

**Rule PQ-2: lanes.** A receive with `priority = p` waits in the lane of the level $`p`$.
A receive without a priority waits in the unrestricted lane (`rholang/src/rust/interpreter/spaces/disciplines/lanes.rs:46-82`).

**Rule PQ-3: no storage for each level.** A record holds its level in the priority slot of its envelope, and a continuation holds its lane in its policy slot (`rholang/src/rust/interpreter/spaces/record.rs:740-1095`).
So the priority queue keeps no storage for each level (I-10).

**Rule PQ-4: heads.** Each level and each lane is a FIFO queue whose head has the least pair (ord, bincode bytes) (`rholang/src/rust/interpreter/spaces/disciplines/priority_queue.rs:307-346`).
The lane of the level $`p`$ sees the head of the level $`p`$ (`rholang/src/rust/interpreter/spaces/disciplines/lanes.rs:75-81`).
The unrestricted lane sees the heads of all levels in ascending level order (`rholang/src/rust/interpreter/spaces/disciplines/priority_queue.rs:459-484`).

**Rule PQ-5: send.** A send offers its datum to the head of the lane of its level and to the head of the unrestricted lane.
The older head that fits fires, and a refusal moves the send on to the other head (`rholang/src/rust/interpreter/spaces/disciplines/priority_queue.rs:490-538`, `705-773`).

**Rule PQ-6: receive.** A receive binds the first matching level head that its lane sees, and it checks its guard once, on that head.
A refusal parks the receive (`rholang/src/rust/interpreter/spaces/disciplines/priority_queue.rs:782-897`).

**Rule PQ-7: peeks.** A peek of a record that is not persistent stores the record again at once, at its order and in its level (Rule E, `rholang/src/rust/interpreter/spaces/disciplines/priority_queue.rs:903-912`).

**Rule PQ-8: settle.** A fire can expose a pair, so the priority queue settles before and after each plan and in a settle job (`rholang/src/rust/interpreter/spaces/disciplines/priority_queue.rs:261-287`).
Strict confluence fails for a priority queue (readiness review S4), so the settle fires the oldest fireable lane head first (`rholang/src/rust/interpreter/spaces/disciplines/priority_queue.rs:942-1037`).
When that fire binds a stored record while a record is in flight, the record in flight lands first (`rholang/src/rust/interpreter/spaces/settle.rs:406-411`).

**Rule PQ-9: params.** The send param and the query param `priority` take a `GInt` of at least 0 (`rholang/src/rust/interpreter/spaces/disciplines/priority_queue.rs:636-643`).
When the space sets the bound `priorities`, the value must be below it, and otherwise the operation fails with `InvalidParam`.
A positional query part fails with `PositionalParamsUnsupported`.

**Rule PQ-10: fire count and re-issues.** The rules SK-5 and SK-6 of the stack hold for the priority queue.
A re-issued element takes its FIFO place in its level, and a re-entered waiter keeps its seniority in its lane ([decision 43](decision-register.md#decision-43)).

### 3.7 Receive queries

**Rule RQ-1: channel of the bind.** A receive bind with a query reads from the channel of the bind (`route_receive` in `reified/reducer_hooks.rs`).
The query is the field `ReceiveBind.query_spec`, and it never changes the channel.
The channel takes the read rule of a receive source.

**Rule RQ-2: route.** The route of the channel decides (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:1459-1502`).
A native space gets the payload and the named params in its consume, and its discipline checks them before the bump.
The default space fails with `QuerySpecUnsupported`, and a user agent fails with `QuerySpecUnsupportedOnAgentSpace` ([decision 77](decision-register.md#decision-77), item TR-2).

**Rule RQ-3: no host channel.** A query never becomes a channel of the host, because the receive carries it as a field of the bind.

### 3.8 Joins

A [join](glossary.md#join) receives on two or more channels at once.
P5 wave W3 lets a join read the collections of one native space, for every discipline ([decision 29](decision-register.md#decision-29)).
The [join engine](glossary.md#join-engine) runs every operation that a join can reach, and the drivers of sections 3.1 to 3.6 run every other operation.
A discipline with the [engine route](glossary.md#engine-route) is the exception: the join engine runs each of its operations (rule ER-1).
The rules below use the group $`G`$ of a waiter $`W`$: the data channels of its binds, in canonical order.
For a collection $`c`$, $`m_W(c)`$ is the number of positions of $`W`$ on $`c`$.

**Rule JN-1: route.** A receive with two or more binds whose channels all route to one native space is a join of that space.
The join keeps its binds in the order of the receive, each with its query (rule RQ-1).
A join must abort with `CrossSpaceJoin` when its channels name two spaces, a space and the default space, or an agent and another target.
A join whose channels all route to one user agent is the translation of section [6](#6-constructs-that-fail-closed).

**Rule JN-2: checks and scope.** A join checks the key of each bind with the outer store and the query of each bind with the discipline, before it stages anything.
The [join scope](glossary.md#join-scope) of an operation is the closure of its collections under the join groups of their data channels.
The transaction of the operation locks every collection of its scope before it stages anything.
A join group with a channel outside the space makes the state `Inconsistent`, and the operation must abort.

**Rule JN-3: group and record.** The waiter of a join waits on its group, which is a [canonical group](glossary.md#canonical-group) ([decision 28](decision-register.md#decision-28)).
A channel can occur more than once in a group, and $`k`$ binds on one collection bind $`k`$ records.
A non-persistent record fills at most one position, and a persistent record can fill several ([decision 118](decision-register.md#decision-118)).
The record of the waiter holds one [join slot](glossary.md#join-slot) for each position of its group.
A fire puts its results back into the bind order of the receive by the slots.

**Rule JN-4: one arrow.** One arrow covers every bind of a join, so the binds all consume, all persist, or all peek.

**Rule JN-5: counters and orders.** A join bumps the counter of each distinct collection of its binds once, when the discipline has a counter (rule OC-1).
The join takes the value of each bump as its order in that collection, and a bag or a set gives the order 0.
A re-issued persistent join keeps the order of its first round in each collection ([decision 43](decision-register.md#decision-43)).
Every other collection that the transaction stages on is bumped once, before its first staging.

**Rule JN-6: windows.** The positions of $`W`$ on $`c`$ see a window of the entries of $`c`$.
On a queue, a stack, or a cell, the window is the first $`m_W(c)`$ entries of the head order of $`c`$.
On a priority queue, the window is the first $`m_W(c)`$ records of each level that the lane of the position sees.

On a bag or a set, the window is every record of $`c`$.
A collection that the group names once takes the pick order of the operation.
A repeated collection takes the deterministic list of [decision 103](decision-register.md#decision-103), with the element in flight first.
An element in flight takes its place in the window of its collection.

**Rule JN-7: heads.** A join waiter fires only when it is the head waiter of each head-only collection of its group ([decision 11](decision-register.md#decision-11)).
On a priority queue, the waiter must be the head of its lane.
A fresh waiter parks at the tail of each of its collections, and a re-issued waiter takes the places of its carried orders.

**Rule JN-8: consume-side search.** The search takes the positions of $`G`$ in order, and it never goes back to an earlier position ([decision 37](decision-register.md#decision-37)).
Each position binds the first unclaimed entry of its window that its pattern binds, and a set position claims the whole class of the entry.
A persistent entry claims nothing ([decision 118](decision-register.md#decision-118)).
A set join of width 2 or more binds the record of its window.
That record is a random matching record in play and the named record in replay.

The guard of the join runs once, over the bound values in bind order.
A position without an entry, or a refusal of the guard, parks the waiter.

**Rule JN-9: produce-side search.** A send offers its datum to the waiters of its collection, in the order of the discipline.
A queue, a stack, or a cell offers it to the head waiter.
A priority queue offers it to the heads of two lanes, the older head first.
A bag or a set offers it to every waiter, in the pick order of the offer.

On a head-only collection a refusal of the head stores the datum ([decision 11](decision-register.md#decision-11)).
Otherwise a refusal moves on to the next waiter ([decision 38](decision-register.md#decision-38)).
For each waiter, the datum binds exactly one position ([decision 28](decision-register.md#decision-28)).
The search tries each position where the datum enters the window, in group order, and it fills the other positions as rule JN-8 does.
So the datum can bind a later position when an earlier position of its collection gives no complete match.

**Rule JN-10: cascade.** A fire can make a parked waiter of the scope fireable ([decision 50](decision-register.md#decision-50)).
The fire can give a head-only collection a new head, or it can move a set class to a new place.
The join engine fires each such waiter in the same transaction, and it visits the changed collections in ascending key order.
On each collection, it fires the head waiter, the oldest lane head of a priority queue, or the first set waiter in canonical order.
It lifts the first non-persistent record that the waiter binds and offers it to the waiter again, with its identity and its seal (`rholang/src/rust/interpreter/spaces/join.rs:4807-4812`).

A persistent record is never lifted, and its re-offer leaves it stored.
A bag has no cascade, because a removal never gives a bag waiter without a guard a new match.
The engine also runs the cascade before the plan of each operation on a space whose discipline cascades.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the lifted record keeps its seal. Before, it kept its cost authority.*

**Rule JN-11: set classes.** After a fire of a waiter that does not peek, each bound set class retires its other non-persistent stored members (rule ST-6).
Each retire is a single-channel COMM of a `K_retire` continuation.
A single-bind receive on a joined set keeps its class fire over $`[D]`$ (rule ST-5).

**Rule JN-12: peeks.** A join that peeks removes each bound non-persistent stored record in its COMM, as the host COMM does.
The same transaction sends each such record again through rule JN-9, in receipt order ([decision 45](decision-register.md#decision-45), Rule E).
After a peek fire, the element in flight is offered again, also when it is persistent ([decision 30](decision-register.md#decision-30)).

**Rule JN-13: fire count and re-issue.** A transaction of the join engine makes at most `FIRE_ROUND_CAP` fires ([decision 49](decision-register.md#decision-49)).
At the cap it commits its fires and re-issues one settle job.
The job carries the owed second sends, the collections that can still owe a fire, and the re-issue of the operation, in this order.
A divergent pair does not stop the transaction, and the operation re-issues itself when the cascade ends (P4 item A10).
A stop that owes nothing re-issues only the operation, or nothing when the operation is complete.

**Rule JN-14: invariant.** Let a transaction of the join engine end with nothing owed.
Then no waiter of its scope fires on every pick of its search.
This holds on a queue, stack, cell, priority-queue, or set space, also when the waiter has a guard.
On a bag space, no waiter of the scope without a guard has a match, and a guarded waiter can keep a match ([decision 37](decision-register.md#decision-37)).
Each re-issue runs in the same deploy, so a completed deploy owes nothing.

**Rule JN-15: merges.** A join transaction bumps the counter of each collection that it stages on, so two branches that touch one ordered collection race (rule OC-5).
A parked join waiter makes every later produce on its channels conflict with every other branch under merge check 3, as a host join does.
Bag and set joins race under merge checks 2 and 3, as host joins do.
Only a parked join of a program leaves a join entry of two or more channels ([decision I-16](decision-register.md#i-16)).

**Example 1: a cascade on two queue collections.** Table 7a shows how one send fires a join and how the cascade then fires a waiter that the join fire exposed.
The waiter W1 is the join `for (@x <- a & @y <- b)`, and the waiter W3 is `for (@u <- b)`.

*Table 7a. A cascade on two queue collections.*

| Step | Event | State after the step |
|---|---|---|
| 0 | The start. | `a` is empty, and `b` holds 5, then 6. The waiters of `b` are W1, then W3, so W1 blocks W3. |
| 1 | The send `a!(1)` offers 1 to W1, the head waiter of `a` and of `b`. The search of W1 binds 1 and the head 5 of `b`. | W1 fires. `b` holds 6, and its head waiter is W3, which matches 6. |
| 2 | The cascade lifts 6 with `K_lift` and offers 6 to W3 again. | W3 fires with `u = 6`, and both collections are empty. |

Without the cascade, the heads of `b` would keep a waiter and a record that match, and rule JN-14 would fail.

**Example 2: a class that moves in a set.** Table 7b shows the case of [decision 50](decision-register.md#decision-50).
The waiter W is the join `for (@x <- s & @1 <- s)` on one set collection `s`, and V is the receive `for (@1 <- s)`.

*Table 7b. A cascade on a set collection.*

| Step | Event | State after the step |
|---|---|---|
| 0 | The start. | `s` holds `a1` with 1, `b` with 2, and the persistent `a2` with 1, in this canonical order. The class of 1 sits at the place of `a1`. |
| 1 | W arrives. Its first position takes the class of 1, and its second position finds no other class of 1. | W parks. |
| 2 | V fires with the class of 1. | `a1` leaves and `a2` stays, so the class of 1 sits at the place of `a2`, after `b`. |
| 3 | The cascade finds that W can fire now: its first position takes `b`, and its second position takes the class of 1. | The engine lifts `b` and offers it to W, so W fires with `x = 2`. `s` holds `a2`. |

### 3.9 VectorDB

A VectorDB collection holds records that can carry a vector, and a receive selects records by a similarity query.
The FIPS puts the data into a vector DB, and a `for` consumes one vector within a distance bound of the query (`Reifying RSpaces.md:255-257`).
The families `hashmap:vectordb` and `vector:vectordb` run `VectorDbDiscipline` (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:240-506`).
A collection that a join reaches runs on the join engine instead ([section 3.8](#38-joins)).
Section [N15 of the design](design.md#n15-phase-p6-the-vectordb-family) explains the code, and decisions 54, 56, 60 and 66 to 71 of the [register](decision-register.md) fix the behavior.

*Table 8. The items of the extension point for VectorDB.*

| Item | VectorDB |
|---|---|
| The head rule of each side | No head. A receive selects by its query (rules VD-4 to VD-6), and a send offers itself to the parked waiters in the pick order of the offer (rule VD-7). |
| The counters of rules OC-1 to OC-6 | None. Every record and every waiter has the order 0 (rule VD-12). |
| Joins | A bind in single mode joins other channels of the space. A bind in list mode fails with `ListModeInJoin` (rule VD-11). |
| Named send params | `embedding` (rule VD-2) |
| The query | A query vector and the keys `metric`, `threshold`, `radius`, `k`, `results`, `scores` and `ids` (rule VD-3) |
| The rules QD-1 to QD-9 | QD-4 and QD-5 hold. Rules VD-4 to VD-7 replace QD-1 to QD-3 and QD-7, rules VD-2, VD-3 and VD-11 replace QD-8, rule VD-10 replaces QD-6, and QD-9 holds trivially with the order 0. |

**Rule VD-1: factory params.** The factory takes `capacity` (required, an `Int` in $`[1, 1\,000\,000]`$) and `dimensions` (required, an `Int` in $`[1, 4\,096]`$).
It also takes `metric` (default `cosine`), one of `cosine`, `dot`, `euclidean`, `manhattan`, `hamming` and `jaccard`, and `mirror`, which must be `"chroma"` (`rholang/src/rust/interpreter/spaces/factory/defaults.rs:65-112`).
A space with `mirror` must have the default qualifier and a metric that ChromaDB indexes: `cosine`, `dot` or `euclidean`. Otherwise the factory fails with `InvalidParam` on `mirror` (gate 9, the creation rule of the discipline, `rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:207-238`).

**Rule VD-2: records.** A send stores its payload with an optional vector (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:766-811`).
The vector is the param `embedding`, or else the payload itself when the payload is exactly one non-empty list of numbers ([decision 66](decision-register.md#decision-66)).
A vector must have the dimensions of the space (`DimensionMismatch`), and its elements must be finite (`NonFiniteValue`).
Any other payload has no vector, so no query with a vector selects it.
The record keeps the vector in its envelope, and Rule E keeps the vector of a record that a peek stores again.

**Rule VD-3: queries.** A receive bind with the query `~ (v; named)` reads the collection of its channel ([section 3.7](#37-receive-queries)).
The checks run before any staging, in this order, so a query with several faults reports one code (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:576-676`):

1. Without a query vector, the keys `ids`, `metric`, `radius`, `scores` and `threshold` fail with `QueryNeedsVector`. The keys `k` and `results` stay valid.
2. `metric` must name one of the six metrics (`InvalidParam`). Without it, the metric of the space applies.
3. The query vector must have the dimensions of the space, and its elements must be finite. A zero vector fails with `ZeroQueryVector` for `cosine`.
4. `threshold` and `radius` exclude each other (`ConflictingParams`). `threshold` is a number in $`[0, 1]`$ for a similarity metric (`ThresholdNeedsSimilarity`), and `radius` is a number $`\ge 0`$ for a distance metric (`RadiusNeedsDistance`).
5. `k` is an `Int` in $`[1, \mathit{capacity}]`$, `results` is the text `"all"`, and the two exclude each other.
6. `scores` is a `Bool`, and `ids` is a list of 32-byte byte arrays.

The similarity metrics are `cosine`, `dot` and `jaccard`, and the distance metrics are `euclidean`, `manhattan` and `hamming`.
Only a linear bind with a simple source takes a query in source text ([syntax contract](syntax-contract.md)).
So only the agent API can give a query to a peek or a persistent receive.
A source program reads the pick order of the operation with them.

**Rule VD-4: the eligible records and their order.** For a query $`Q`$, the eligible set $`E`$ holds each record that passes three filters (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:923-958`):

- With `ids`, the hash of the source produce of the record is one of the ids.
- With a query vector, the score of the record is defined. So the record has a vector, a `cosine` record has a norm above 0, and a `hamming` or `jaccard` record is binary.
- The score passes the bound `threshold` or `radius`.

The records start in the pick order of the operation ([decision 102](decision-register.md#decision-102)).
With a query vector, a stable sort puts the better exact score first (`rholang/src/rust/interpreter/tensor/exact.rs:426-465`).
Equal scores keep the pick order of the operation in single mode and the canonical order of DR-75 in list mode.
A higher similarity and a lower distance are better.
Without a query vector, a single read takes the pick order of the operation, and a list read keeps the canonical order of DR-75.
Figure N15.2 of the design shows the selection.

**Rule VD-5: single mode.** A receive without `k` and `results` takes the first record of $`E`$ whose payload its pattern binds (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:1694-1749`).
It checks its `where` guard once, on that record, and a refusal parks the receive ([decision 37](decision-register.md#decision-37)).
The fire is one COMM over $`[D]`$. With `scores = true`, the receive binds `[score, value]`.
Without a record, the receive parks, with its query in the policy slot of its envelope.

**Rule VD-6: list mode.** A receive with `k` or `results = "all"` binds one value: the list of the first $`\min(k, |E|)`$ records of $`E`$, or of all of $`E`$ (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:1180-1197`).
Each element of the list is the payload value of a record, or `[score, value]` with `scores = true`.
The payload value of a send with one datum is that datum.
The payload value of a send with $`n`$ data is the list of the $`n`$ data.

The receive fires when the list is not empty, its pattern binds the list, and its guard admits the list. The guard is checked once.
The fire is one COMM over $`[D]`$ with the first member of the list, and `K_retire` retires the other non-persistent members ([decision 101](decision-register.md#decision-101)). Otherwise the receive parks on $`[D]`$ with its query (LM-b, [decision 66](decision-register.md#decision-66)).

A list of one member keeps the random state of that member.
A longer list merges the random states of its members in delivery order (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:897-915`).

**Rule VD-7: sends.** A send offers its datum $`x`$ to the parked waiters in the pick order of the offer (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:1106-1151`):

- A single-mode waiter takes $`x`$ when $`x`$ is eligible for its query, its pattern binds $`x`$, and its guard admits.
- A list waiter $`W`$ takes $`x`$ when $`x`$ is in the list $`L(W, R + x)`$, its pattern binds that list, and its guard admits.
- A waiter without a query takes $`x`$ as a bag waiter does.
- A guard refusal moves the send to the next waiter ([decision 37](decision-register.md#decision-37)).

The fire is one COMM over $`[D]`$ that binds $`x`$.
When a list waiter does not peek, each other non-persistent member of its list leaves through a `K_retire` COMM in the same transaction (`rholang/src/rust/interpreter/spaces/disciplines/query.rs:382-417`).
A send that no waiter takes is stored, below the capacity (rule VD-12).

**Rule VD-8: fires and rounds.** Table 6 of rule QD-4 decides the survivors of each fire, and rule QD-5 decides the next step.
One fire count runs through the transaction, its tail included ([decision 49](decision-register.md#decision-49)).
A divergent pair re-issues the operation at the end of the transaction, after the tail. A stop at `FIRE_ROUND_CAP` carries the owed work in one settle job.
A re-issued element keeps its record and its identity ([decision 43](decision-register.md#decision-43)).

**Rule VD-9: peeks.** A peek fire removes each non-persistent record that it binds, as the host COMM does ([decision 45](decision-register.md#decision-45), Rule E).
The same transaction sends each removed record again with its vector, the last owed record first (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:1830-1867`).
A send that fires a peek waiter keeps its datum in flight and offers it to the next waiter ([decision 30](decision-register.md#decision-30)).

**Rule VD-10: LIST-CASCADE.** After each removal, the tail checks the parked list waiters in the canonical order (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:1919-2060`).
It fires the first waiter whose list $`L(W, R)`$ is not empty, binds its pattern and passes its guard.
The fire lifts the first member of the list with `K_lift`, when the member is not persistent, and offers it to the waiter.
The tail repeats until no parked list waiter can fire, or until the fire count reaches `FIRE_ROUND_CAP`.

So at the end of each transaction, no parked waiter without a guard can fire on the records (`vdb_no_pending_match`, S22 of `VectorDbDiscipline.v`).
A waiter that its guard refused on a better record can still fire later on a worse one ([decision 37](decision-register.md#decision-37)).

**Rule VD-11: joins.** A join of the space can name a VectorDB collection in single mode ([section 3.8](#38-joins)).
Each bind sees its own eligible records in its own order, and the engine fires the join over one record of each bind (`JoinWindow::Query`).
A removal never makes a single-mode join waiter without a guard fireable, so single-mode joins need no cascade.
A bind in list mode fails the join with `ListModeInJoin`, because a list is one value of one bind (`rholang/src/rust/interpreter/spaces/join.rs:354-404`).
Without a query, a VectorDB bind of a join reads the order of `Scan`.

**Rule VD-12: capacity and merges.** A VectorDB collection has no counter, so every record and every waiter has the order 0.
A store fails with `CapacityExceeded` when the collection holds `capacity` records, before the plan stages it (`rholang/src/rust/interpreter/spaces/generic.rs:1640-1649`).
A send declares no own first operation ([declared source](glossary.md#declared-source)), so a send into a full collection commits its [anchor](glossary.md#anchor) alone.
The error then fails the deploy (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:381-391`).
A store of Rule E never exceeds the capacity, because its COMM removed the record in the same transaction.

*Changed by the base change to `ca-canary` ([decision 158](decision-register.md#decision-158)): a send into a full collection commits its anchor before it fails. Before, the store failed before anything was staged, and the job committed nothing.*

Two concurrent branches that write one collection merge with no conflict, as on a host channel.
So `capacity` is a soft bound ([decision 71](decision-register.md#decision-71)).
A merge can exceed it by the stores of the merged branches.
Every store then fails until removals bring the count below `capacity`.

**Rule VD-13: delivered values.** Every decision of the discipline compares exact values ([decision 54](decision-register.md#decision-54)).
A delivered score is the `f64` nearest to the exact value, with ties to even, written $`\mathrm{RN}_{53}`$ (`rholang/src/rust/interpreter/tensor/exact.rs:517-536`).
`cosine` and `euclidean` deliver the correctly rounded square root of an exact value.
A delivered value beyond the finite range of `f64` fails with `ValueOutOfRange`.
Figure N15.1 of the design shows the number model.

**Rule VD-14: work of the discipline.** A read, a decode, a comparison or a copy of the discipline charges nothing ([decision 89](decision-register.md#decision-89)).
The rows of a VectorDB operation charge as host operations (rule SM-8a), so a deploy fails on its phlo limit only ([decision 87](decision-register.md#decision-87)).

*Changed by [decision 89](decision-register.md#decision-89): before the merge of `4c58a925f`, each read, decode, comparison and copy was reserved before it ran ([decision 42](decision-register.md#decision-42)).*
*At the v6 limits, a natively certified deploy held only a small VectorDB collection.*
*In native play, 8 records and 8 list waiters used 0.54 of the limit of `VerificationBytes`, and 16 of each exceeded it ([verification section 16](verification.md#16-phase-p6-step-5-native-certification-of-the-vectordb-shapes)).*
*A program at the round cap needed about 19 times that limit in native replay.*

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the rows of an operation charge as host operations, and no space operation reserves host work. The four lines above describe the native execution of the old base. Before, the rule stated the work in native execution, and a deploy failed on its phlo budget only.*

## 4. Qualifiers

A [qualifier](glossary.md#qualifier) sets the persistence and the concurrency of a space.

### 4.1 Default

**Rule QF-1: the default qualifier.** A constructor without a qualifier creates a space with the qualifier `"default"`.
The constructor `"default"` has the same effect.

**Rule QF-2: durable.** A default space is durable.
Its ids use the uppercase [KIND](glossary.md#kind) bytes, and its records are ordinary channels of the RSpace of the node.
A checkpoint and a restart must keep its config record, its counters, its records, and its waiters.
After a restart, the first operation reads the space from the trie and pays what a node without a restart pays (NE-2).

**Rule QF-3: concurrent.** A default space accepts operations from parallel branches of one deploy and from many deploys.
Racing play runs the transactions of one space in arrival order (rule DT-3), and it runs the operations of different spaces in parallel.

**Rule QF-4: families.** Every outer store takes the qualifiers `"default"`, `"temp"` and `"seq"`, except the HashSet store, which takes only `"seq"`.
A HashSet constructor with another qualifier must abort with `BadConstructorArgument`.
*Changed by [decision 90](decision-register.md#decision-90) (C6, step D): the rule named native and legacy execution. Spaces now run only in native execution.*

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): spaces run in the play, the rigged replay and the reporting of `ca-canary`. Before, spaces ran only in native execution.*

### 4.2 Temp

A temp space lives for one deploy (FIPS 275-277, [decision I-4](decision-register.md#i-4)).
Phase P7 adds it ([decision 73](decision-register.md#decision-73)).

**Rule QF-5: one deploy.** A constructor with the qualifier `"temp"` creates a space that lives until the end of the deploy that created it.
Its state stays in the hot store of the node and never reaches a checkpoint.

**Rule QF-6: ephemeral ids.** Every id of a temp space uses the lowercase form of its [KIND](glossary.md#kind) byte, `kind | 0x20`.
Its space id comes from the message that created it (SM-1), so two deploys never share an id.

**Rule QF-7: events and charges.** An operation on a temp space emits the events and makes the host charges of the same operation on a default space (rule SM-8a).
Replay pairs these events, and the deploy pays for them.
A send pays its storage charge also when the sweep later removes its record, so no refund applies.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): an operation on a temp space makes the host charges of the same operation. Before, it made the observer calls of that operation, and a send paid its introduction.*

**Rule QF-8: the sweep.** Each root evaluation keeps a book of the temp spaces that it created and of the volatile channels that its space transactions locked.
The creation job of a temp or seq space records the space in the book as its last step, after its commit ([decision 83](decision-register.md#decision-83)).
The factory replies after the job, so every holder of the handle or of a name of the space causally follows the record.

*Changed by [decision 90](decision-register.md#decision-90): before, no [reduction participant](glossary.md#reduction-participant) ran while a job ran, so the book changed only between the steps of the participants.*

After every detached task of a root evaluation, the node [sweeps](glossary.md#sweep) the channels of the book: it removes their data rows only (`rspace++/src/rspace/space_store_handle.rs:4503-4575`).
The waiting continuations and the join records of the swept spaces stay as dead entries, and no name reaches them after the sweep.
The sweep runs after the drain of the root evaluation, on success and on failure, and it emits no event and no charge (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:317-332`).
Play, replay and reporting sweep at the same point, so their post-states are equal.
The sweep keeps the root of a deploy only when every change of the deploy is a swept data row (`sweep_root_neutral`, `VolatileSweep.v:1319`).
A failed sweep breaks an invariant of P7, and the deploy fails with `BugFoundError` (`rholang/src/rust/interpreter/reified/runtime.rs:155-169`).

*Changed by the base change to `ca-canary` ([decision 159](decision-register.md#decision-159)): the sweep removes data rows only, and reporting sweeps as play and replay do. Before, the sweep also removed the waiting continuations and the join entries, and native replay swept too.*

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): a failed sweep gives a `BugFoundError` of `ca-canary`. Before, it gave a `BugFoundError` of the class `Platform`.*

**Rule QF-9: dangling ids.** An id of a temp space that the current root evaluation did not create belongs to a deploy that has ended.
A send or a receive on a name of such a space aborts with `DanglingName`.
A call on its handle, a `use` block and a `new x : s` binding abort with `DanglingHandle`.
`getSpaceAgent` replies the typed error `DanglingHandle`.
Each error names the space id in lowercase hex, and the check costs nothing beyond the evaluation that reaches it.

**Rule QF-10: no mirror.** A temp space takes no `mirror` param, so its constructor aborts with `InvalidParam` on `mirror` (gate 9).

### 4.3 Seq

A seq space is a temp space whose channels are linear (FIPS 279-285, [decision 73](decision-register.md#decision-73)).
A name of a seq space is never sent, and each channel of the space is used by one sequential process.

**Rule QF-11: seq spaces.** A constructor with the qualifier `"seq"` creates a seq space in play, in rigged replay and in reporting.
A reducer without a host store must abort each factory call with `RuntimeUnavailable` before the gates of rule FA-6 (`rholang/src/rust/interpreter/reified/factory.rs:98`).
The rule also holds for every HashSet family, which takes only `"seq"`.
*Changed by [decision 90](decision-register.md#decision-90) (C6, step D): legacy execution refused `"seq"` with `QualifierUnavailable`, because host operations bypassed the scheduler there.*

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): seq spaces exist in the play, the rigged replay and the reporting of `ca-canary`. Before, they existed only in native execution, and every factory call outside it aborted with `RuntimeUnavailable`.*

**Rule QF-12: one deploy.** A seq space is a temp space, so the rules QF-5 to QF-10 apply to it.

**Rule QF-13: seq names.** A seq name is a name `n(sid…)` of a seq space that the current root evaluation created.
The handle of a seq space is not a name, so a program may send it.

**Rule QF-14: never sent.** While the root evaluation holds a seq space, the node checks the data of every send before any mutation.
A send whose data holds a seq name at any depth must abort with `SeqSent`, and the error names the space id.
The check covers data, quoted processes, bundles, collections and the message of a handle call.

The root evaluation holds a seq space from the end of the job that created it (QF-8).
Every holder of a name of the space causally follows that end.
So a check finds the space of each seq name in the data of its send.

*Changed by [decision 90](decision-register.md#decision-90): before, a check read the book in its reduction participant before the participant dispatched.*
*So all checks between two jobs read the same seq spaces.*

Two sends are exempt from the check of QF-14.
In a send to the handle of a seq space, the channel argument of the method `produce` may hold names of that space.
The forwarder of a handle continuation sends the arguments of a call to the handle process, and the node does not check it again.
The replies of system processes are not sends of the program, so the reply of `gensym` carries its seq name.

**Rule QF-15: one chain of uses for each channel.** Each channel of a seq space has its own claim: the number of its last use ([decision 91](decision-register.md#decision-91)).
An operation may use a channel only when the channel has no claim or its last use is in the causal history of the operation.
Otherwise the deploy must abort with `SeqConcurrent`, and the error names the space id.

A program operation uses each channel where it stores a record, parks a waiter, or fires.
A send uses the data channel of its datum.
A receive uses the channel where it waits, and a PathMap receive waits on its prefix channel.
A fire uses the channels of its waiter and the channels of its records.

*Changed by [decision 91](decision-register.md#decision-91): before, a claim was the participant path of the last use, and an operation had to descend from that use.*

**Rule QF-16: no use.** The methods `gensym`, `config` and `qualifier`, the allocations of `new x : s`, the factory, `getSpaceAgent` and the entry of a `use` block use no channel.
A re-issue at a divergent pair or at the round cap and a settle job are internal jobs, so they use no channel either.

**Rule QF-17: claims after success.** An operation stores its claims only after its commit succeeded.
An operation that fails, or a transaction that the node drops, changes no claim.

**Rule QF-18: consequences.** A routed send `x!(v)` ends the chain of `x`, because a send has no continuation and a split removes its parent.
A parked receive on `x` also ends the chain of `x`, and it never fires.
A program uses a channel again with sync handle calls such as `S!?("produce", *x, m); P`, because `P` runs below the reply of the call.

**Rule QF-19: charges.** The check of a send and the check of a claim charge nothing ([decision 89](decision-register.md#decision-89)).

*Changed by [decision 89](decision-register.md#decision-89): before the merge of `4c58a925f`, the check of a send reserved one `VerificationOperations` unit for each node of its data.*
*It also reserved the `VerificationBytes` of each id and the `SearchStateBytes` of its work list.*
*For each name of an ephemeral space, it reserved a search in the set of seq spaces.*
*The check of a claim reserved its lookups and its comparison of participant paths on the meter of its job.*

## 5. Theories

A factory call may name a builtin theory with `free Th()`, where `Th` is one of `Nat`, `Int`, `String`, `Bool`, and `Any` ([decision 9](decision-register.md#decision-9), item 1).
The theory decides which values a send may add to the space and which stored data a receive may take.
The [theory seam](theory-seam.md) explains the design and the data flow, and [F1r3lang integration](f1r3lang-integration.md) states the plan for installed theories.

**Rule TH-1: builtins.** A builtin decides a value by its shape alone.
The predicate $`\mathrm{sole}(v)`$ holds when $`v`$ has exactly one expression, every other field of $`v`$ is empty, and $`v`$ uses no connective.
Table 11 gives the values of each builtin.
So the string `"Nat(42)"` is not in `Nat`, and neither is the par `1 | 2` or `Nil`.

*Table 11. The builtin theories.*

| Theory | A value $`v`$ is in the theory when |
|---|---|
| `Nat` | $`\mathrm{sole}(v)`$, and the expression is a `GInt` of at least 0 or a non-negative `GBigInt` |
| `Int` | $`\mathrm{sole}(v)`$, and the expression is a `GInt` or a `GBigInt` |
| `String` | $`\mathrm{sole}(v)`$, and the expression is a `GString` |
| `Bool` | $`\mathrm{sole}(v)`$, and the expression is a `GBool` |
| `Any` | Always |

**Rule TH-2: identity.** The config of a space holds the [identity](glossary.md#theory-identity) of its theory, never a handle, a token, or an epoch.
The identity has eight fields.
They are a version, a language fingerprint, a category, a category name, a theorem id, a checker ABI, a limit profile, and the arguments.
A builtin has the language `"rrs:builtin"`, the category `"Proc"`, and the ABI `"rrs:structural:v1"`.
Its limit profile is one work unit and no evidence, and it has no arguments.

**Rule TH-2a: identity bytes.** The config slot `"theory"` holds `Nil` or one `GByteArray` with the canonical bytes of the identity ([decision 74](decision-register.md#decision-74)).
The bytes hold the eight fields in their order of declaration.
The version is an `i64` and each limit is a `u64`, all in big-endian form.
Each string and each argument comes after its length, which is a big-endian `u32`, and the arguments come after their count.
The decoder accepts exactly the image of the encoder, so a decoded identity encodes to its input bytes.

The `config` reply of a handle shows the identity as a map with the keys `version`, `languageFingerprint`, `category`, `categoryName`, `theoremId`, `checkerAbi`, `limitProfile`, and `args`.

**Rule TH-3: resolution.** Each config read resolves the identity to a checker of this build.
This build resolves only the structural builtins: the builtin fields with a builtin theorem id, no arguments, and any limit profile.
Every other identity fails with `TheoryUnavailable`, which names its theorem id.
The resolution is a function of the identity alone.
So a restarted node, a validator in replay, and a node that attaches later resolve one identity to one checker.

**Rule TH-4: the factory gate.** Gate 4 of a constructor (Rule FA-6) accepts a builtin name without arguments, and the config stores its identity.
A builtin with arguments fails with `BadConstructorArgument`.
Any other name fails with `UnknownTheory`, which names the nearest builtin within two edits, or no builtin.

**Rule TH-5: admission of a send.** On a space with a theory, the checker admits each value of a send in order.
The admission runs after the config read and the gates of the send, and before any staging or counter bump.
The first value that the checker refutes aborts the deploy with `TheoryRefuted`.
The first value that the checker cannot decide aborts the deploy with `TheoryUndetermined`.
Both errors name the theory and the index of the value.

The admission covers a routed send, the handle `produce`, and each round of a re-issued send.
A second send of Rule E, a re-store, and a re-offer carry admitted data, so they are not admitted again.

**Rule TH-6: check at a match.** After the `where` guard admits a match, the checker checks each stored datum of the match with the values that its bind captures.
A verdict other than `Proven` is a guard refusal: a scan receive parks, a head blocks, and a join keeps the search of [decision 37](decision-register.md#decision-37).
A datum in flight is not checked, because its send admitted it.
Such a datum is the datum of a send, or a record that a cascade or a re-offer carries.

In list mode, each stored member is checked, and one refusal refuses the list.
On a PathMap space, the checker checks the own payload of the datum, not its re-rooted value.
A builtin checks each stored value again, so a datum that it admitted is always `Proven`.

**Rule TH-7: attach.** Each config read decodes the identity and resolves it (Rule TH-3).
*Changed by [decision 89](decision-register.md#decision-89): the read was charged as host work before the merge of `4c58a925f`. A read now charges nothing.*

**Rule TH-8: charges.** A theory check adds no phlo, because the storage charge of a send already pays for its values (rule SM-8a).
A check charges nothing else, in play and in replay.
A limit profile of zero units gives `Undetermined` before the check reads the value.

*Changed by [decision 89](decision-register.md#decision-89): each check of a builtin reserved one `VerificationOperations` unit before the merge of `4c58a925f`.*
*Before the merge, the identity bytes added less than a tenth to the charge of a config read ([decision 74](decision-register.md#decision-74)). The bytes stay as the state format.*

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the storage charge of a send pays for its values. Before, the introduction bytes of the send paid for them.*

**Rule TH-9: leases.** A theory may give a lease for a commit.
The fire of a match takes one lease for each stored datum that the check proved ([decision 124](decision-register.md#decision-124)).
The commit must revalidate each lease under the authority of its language.
A check takes no lease.

The lease check `check_leases` runs after the whole staging (`rholang/src/rust/interpreter/spaces/generic.rs:3161-3170`).
So a transaction with two or more leases first commits each fire and store that it staged, and then it fails with `NestedCommitGuard`.
This holds until the guard composition of P12 ([decision 158](decision-register.md#decision-158)).
The builtins attach no lease.

*Changed by the base change to `ca-canary` ([decision 158](decision-register.md#decision-158)): the transaction commits its staged operations before it fails. Before, a transaction with two or more leases aborted with `NestedCommitGuard` before its commit.*

**Rule TH-10: test checkers.** The checkers with a lease, with a refusal at a match, or with a starved limit profile exist only in test builds.
So the library tests of `spaces/theory` check them.

## 6. Constructs that fail closed

A construct that this version does not implement fails closed with a deterministic code ([decision 34](decision-register.md#decision-34), item A9).
The [syntax contract](syntax-contract.md#meaning-at-run-time) lists each such construct with its code.
Phase P7 replaced the code `TheoryUnavailable` of a theory in a constructor with the rules of section [5](#5-theories).
The code stays for an identity that names no checker of this build (Rule TH-3).
Phase P8 replaced the code `AgentSpacesUnavailable` with the rules of spaces that user agents implement, and P8 step 4 retired the code.

Since P8 step 2, a send on a space of a user agent becomes a method call on the agent.
Items TS-1 to TS-3 and R7A-1 of [decision 77](decision-register.md#decision-77) define the call.

Since P8 step 3, a receive on a space of a user agent becomes a translation, which items TR-1 to TR-8 of decision 77 define.
These rules hold:

1. **One agent.** The channels of every bind must route to one agent, whose references are equal sorted `Par`s. A mix of targets must abort with `CrossSpaceJoin`, and a query must abort with `QuerySpecUnsupportedOnAgentSpace`.
2. **One guard owner.** The guard goes to the one bind that owns the binders that it reads, or to bind 0 when it reads none. A guard that reads the binders of two or more binds must abort with `AgentGuardSpansJoin`.
3. **Self-describing matchers.** The id of the matcher of bind $`i`$ holds the canonical state of the bind. A state that prost cannot decode must abort with `AgentPatternTooDeep` before any receive.
4. **The call comes last.** The matcher receives and the body receive come first, and the call `A!(sink, "consume", pairs, arrow, b)` comes last, because only the call can fire.
5. **Body equivalence.** The body capability binds one map from the global position of each binder to its value. So the body binds the values that the native receive binds.

A native handle runs the receive that the matchers of one translation describe (items HC-1 to HC-3).
It replies `MatcherSetMismatch` when the matchers do not describe one receive.
The [agent API](agent-api.md#5-handle-methods) gives the checks of the handle method `consume`.

Since P8 step 4, a `use` block on a user agent enters the context of the agent.
A `new` with agent binders becomes a translation.
Items TN-1 to TN-5 of decision 77 define it.
An agent binder is a plain binder whose annotation names a user agent.
In the context of an agent, a plain binder without an annotation is an agent binder too.
These rules hold:

1. **The draws of HEAD.** The `new` draws every name of HEAD first. Native and default binders get the names of HEAD, and the native allocation jobs run before any call.
2. **One call per agent binder.** Each agent binder `a` makes the call `A!(r_a, "gensym")` on its agent, with a fresh reply name `r_a`. Each call is a term of its own, with its own random state.
3. **The resume term.** The receives on the reply names nest in the order of the agent binders. When every agent replies, the match binds every binder of the `new` in its order and runs the body in the context of the `new`.
4. **Agent-minted names.** An agent binder gets the read-write bundle of the tuple `(AGENT_TAG, A, raw)` of its reply `raw`. R4 routes this name to the agent `A` with the channel `raw`.
5. **No reply.** An agent that does not reply leaves the resume term parked, and the body does not run.

## 7. Conformance

Table 9 maps each rule to the formal evidence and to the tests that check it.
The [verification dossier](verification.md#11-phase-p4-the-hashmapqueue-slice) gives the commands and the results.
A Rocq theorem shows the file and the line of its statement, and a TLA+ invariant shows its id in the invariant map.
The invariants of `RiggedSpaceReplayOrder.tla` have no id in the invariant map, so their rows name the module.

*Table 9. The rules of this specification and their evidence.*

| Rule | Formal evidence | Tests |
|---|---|---|
| SM-1 | `sid_derivation_deterministic` (`SpaceFactory.v:722`), `space_already_exists_is_deterministic_abort` (`SpaceFactory.v:872`) | `prop_sid_derivation_deterministic`, `space_already_exists_aborts` |
| SM-2 | `counter_and_config_roundtrip` (`RecordEnvelope.v:1102`), the TLA+ invariant `HandleUnique` (U5) | `prop_counter_and_config_records_roundtrip`, `space_meta_channels_config_record` |
| SM-3 | The TLA+ invariant `DanglingIsDeterministicError` (U6) | `reified_handle_dangling_aborts`, `space_queue_dangling_name_aborts`, `reducer_dangling_handle`, `reducer_attach_costs` |
| SM-4, SM-5 | `storage_id_injective` (`Namespace.v:732`), `space_and_collection_counters_distinct` (`Namespace.v:789`) | `space_meta_channels_counters`, `space_queue_events_namespaced` |
| SM-8, SM-8a | The P1 headlines of the substrate, which section [4 of the dossier](verification.md#4-rocq-models) lists, and the TLA+ invariant `VerdictAgreement` of `RiggedSpaceReplayOrder.tla` in its scenario `fail` ([decision 158](decision-register.md#decision-158)) | `space_queue_observer_parity`, `reified_p4_smoke_hashmap_queue_play_and_replay`, `space_send_and_receive_charge_the_host_schedule`, `space_errors_have_their_class_and_cost`, `space_queue_out_of_phlo_at_each_charge_class_replays_equal` |
| SM-9 | `queue_plan_permutation_invariant` (`HeadOnlyDisciplines.v:1556`) | `prop_queue_plan_permutation_invariant`, `space_queue_ord_survives_restart` |
| SM-10 | `route_rules` (`SpaceRefs.v:875`), `space_name_route_ignores_ctx` (`SpaceRefs.v:903`), `ordinary_channels_route_default` (`SpaceRefs.v:1096`) | `prop_route_rules`, `reducer_space_routing_ordinary_unchanged` |
| HM-1, HM-2 | `canon_respects_par_eq` (`Namespace.v:1043`) | `prop_canonical_inner_bytes_respects_par_eq` |
| HM-4 | `name_id_routes_to_sid` (`Namespace.v:1003`) | `prop_name_id_routes_to_sid`, `space_handle_methods_gensym` |
| OC-1, OC-3 | `queue_ord_fresh` (`HeadOnlyDisciplines.v:1050`) | `prop_queue_ord_fresh`, `space_queue_counter_bump_shape` |
| OC-2 | `first_ops_race_on_space_counter` (`CounterConflict.v:941`) | `prop_first_ops_race_on_space_counter`, `space_counter_first_operation_bumps_the_space_counter` |
| OC-4 | None | `space_counter_rejects_corrupt_counters` |
| OC-5 | `ordered_writes_race_on_counter` (`CounterConflict.v:912`), `ordered_reads_race_on_counter` (`CounterConflict.v:926`), `same_block_ops_chain` (`CounterConflict.v:1115`), `shared_collection_race` (`CounterConflict.v:891`) | `space_queue_counter_race_conflict_enq_deq`, `space_queue_counter_race_conflict_same_block_one_chain`, `space_collection_conflicts_cell_writes_race`, `space_collection_conflicts_stack_push_pop_race`, `prop_cell_ops_race_on_counter` |
| OC-6 | `merge_without_race_is_serializable` (`CounterConflict.v:1491`), `crossed_stacks_without_removal_counters_fabricate` (`CounterConflict.v:2580`), the TLA+ invariant `NoMergedOrderFabrication` (U4, and V16 with `MC_CounterConflict_Stacks.cfg`) | `prop_nonracing_queue_branches_serializable`, `space_queue_counter_race_conflict_unrelated_queues_merge`, `prop_merged_stack_state_is_serial`, `space_collection_conflicts_crossed_stacks` |
| QD-1 | `queue_head_is_min_ord` (`HeadOnlyDisciplines.v:530`) | `prop_queue_candidates_head_only` |
| QD-2, QD-3 | `queue_head_blocks` (`HeadOnlyDisciplines.v:1222`), the TLA+ invariant `HeadBlocks` (U2) | `space_queue_head_only_data_head_blocks`, `space_queue_head_only_waiter_head_blocks` |
| QD-4, QD-5 | `queue_loop_bounded_or_reissues` (`HeadOnlyDisciplines.v:1384`) | `space_queue_reissue_persistent_send`, `space_queue_reissue_peek_produce`, `space_queue_divergent_pair_exhausts_phlo` |
| QD-6 | `queue_produce_preserves_inv` (`HeadOnlyDisciplines.v:932`), `queue_consume_preserves_inv` (`HeadOnlyDisciplines.v:952`), the TLA+ invariants `QuiescentNoPendingMatch` (U1) and `ShadowedNoPendingMatch` (U9), `queue_reentry_preserves_shadow_inv` (`HeadOnlyDisciplines.v:2716`), `queue_quiescent_inv` (`HeadOnlyDisciplines.v:2785`) | `prop_queue_produce_preserves_invariant`, `prop_queue_consume_preserves_invariant`, `prop_queue_shadow_invariant_with_inflight` |
| QD-7 | `queue_fifo` (`HeadOnlyDisciplines.v:1139`), `queue_fifo_with_reentries` (`HeadOnlyDisciplines.v:2950`), the TLA+ invariants `FifoOrder` (U3) and `LeaveOrder` (U12) | `space_queue_head_only_fifo_delivery`, `prop_queue_fifo_with_reentries` |
| QD-8 | None | `space_joins_queue_programs_run_as_joins`, `space_queue_send_params_rejected`, `space_queue_query_rejected` |
| QD-9 | `queue_reissue_keeps_ord` (`HeadOnlyDisciplines.v:2377`), `queue_head_blocks_reentry` (`HeadOnlyDisciplines.v:3025`), `persistent_reentry_never_spent` (`HeadOnlyDisciplines.v:2346`), the TLA+ invariants `ReissueKeepsOrd` (U10), `IntroducedOnce` (U11) and `FifoOrder` (U3) | `space_queue_reissue_reenters_ahead_of_younger_records`, `prop_queue_reissue_keeps_first_round_ord`, `prop_queue_reentry_head_blocks` |
| QF-1, QF-4 | `qualifier_matrix` (`SpaceFactory.v:444`) | `prop_qualifier_matrix`, `space_urn_factory_qualifier_support_matrix` |
| QF-2 | The TLA+ invariant `DurableSurvivesRestart` (U7) | `prop_handle_survives_checkpoint_reset`, `reified_handle_persisted_restart_replay`, `prop_attach_warm_cold_cost_equal`, `space_lazy_attach`, `space_checkpoint_reset`, `space_attach_warm_cold_cost_equal`, `space_restart_rehydrate_three_processes` |
| QF-3 | The TLA+ invariant `HandleCallsMergeLikeContracts` (U8) | `reified_handle_cross_block_merge_no_conflict` |
| QF-5, QF-6 | `qualifier_matrix` (`SpaceFactory.v:444`), `ephemeral_durable_disjoint` (`Namespace.v:867`) | `reducer_qualifier_matrix`, `space_temp_replay_equal_hashmap` to `space_temp_replay_equal_vector`, `reified_factory_ephemeral_staging`, `pattern_enforcement_temp_rows` |
| QF-7 | The P1 headlines of the substrate | `reified_ephemeral_cost_charged` |
| QF-8 | `sweep_complete` (`VolatileSweep.v:1758`), `sweep_exact` (`VolatileSweep.v:957`), `sweep_root_neutral` (`VolatileSweep.v:1319`), and `CheckpointReplay.tla` with the controls `DataResidueUnsafe.cfg` and `FullSweepUnsafe.cfg` ([decision 159](decision-register.md#decision-159)) | `prop_sweep_complete`, `space_temp_swept_at_deploy_end`, `replay_sweep_keeps_the_waiting_continuations_and_the_estimate`, `space_temp_failed_deploy_reverts`, `space_temp_many_volatile_keys_export`, `space_queue_out_of_phlo_sweep_replays_equal`, `reified_sweep_runs_at_each_entry_point_of_the_reducer`, `reified_sweep_runs_at_each_casper_entry_point` |
| QF-9 | `dead_ephemeral_dangling` (`VolatileSweep.v:1793`) | `prop_dead_ephemeral_dangling`, `reified_ephemeral_dangling_next_deploy`, `reified_ephemeral_dangling_charge_is_fixed`, `reducer_dangling_handle` |
| QF-10 | The gate 9 model `check_mirror` of `SpaceFactory.v` | `mirror_temp_never_mirrored`, `reducer_qualifier_matrix`, `pattern_enforcement_one_deploy_unsupported_pairs_reject` |
| QF-11 | `qualifier_matrix` (`SpaceFactory.v:444`), the TLA+ invariant `QualifierSupport` (V6) | `prop_seq_qualifier_support`, `reducer_qualifier_matrix`, `pattern_enforcement_seq_rows`, `reified_factory_rejects_bad_constructor_before_any_effect` |
| QF-13, QF-14 | `seq_name_iff` (`Namespace.v:1150`), the TLA+ invariant `SeqNotSent` (V5) | `prop_seq_scan_finds_every_seq_name`, `reducer_seq_payload` |
| QF-15, QF-16, QF-17 | The TLA+ invariants `SeqCausalChain` (V4) and `ClaimTracksLastUse` (V8) | `prop_seq_claim_causal_chain`, `reducer_seq_atomic_guard`, `pattern_enforcement_seq_rows` |
| QF-18 | The TLA+ invariant `SeqCausalChain` (V4) | `reducer_seq_atomic_guard` |
| FA-1 | `registered_families_complete` (`SpaceFactory.v:1508`) | `prop_registered_families_complete`, `space_factory_families_registered`, `a_kind_registered_in_a_test_plugs_into_the_registry` |
| FA-2 | `space_match_is_injected_match` (`Match.v:644`) | `space_families_dispatch_by_config`, `space_family_dispatch_by_config` |
| FA-3 | `aliases_bind_family_capability` (`SpaceFactory.v:1597`) | `prop_aliases_bind_family_capability`, `reified_getspaceagent_alias_equal`, `an_alias_of_a_kind_family_names_the_factory_of_its_family` |
| FA-4, FA-6 | `constructor_params_validated` (`SpaceFactory.v:2002`) | `prop_constructor_params_validated`, `space_factory_kwargs_unknown_param_with_suggestion`, `space_family_param_rules_agree_with_the_built_in_table`, `the_param_rules_and_the_creation_rule_check_a_constructor` |
| FA-5 | `priorities_validated` (`SpaceFactory.v:2139`), `array_size_validated` (`SpaceFactory.v:2252`) | `prop_priorities_validated`, `prop_array_size_validated` |
| FA-7 | `array_size_validated` (`SpaceFactory.v:2252`) | `space_factory_kwargs_are_stored_canonical` |
| TH-1 | `builtin_decidable_structural` (`TheoryAdmission.v:254`) | `prop_theory_builtin_decidable`, `theory_nat_accepts_bigint_nonneg`, `theory_nat_rejects_minus1_string_par` |
| TH-2, TH-2a | `identity_bytes_roundtrip` (`TheoryAdmission.v:822`) | `prop_theory_identity_bytes_roundtrip`, `theory_identity_persisted_no_handle`, `theory_config_slot_is_one_compact_par` |
| TH-3, TH-7 | `resolve_identity_deterministic` (`TheoryAdmission.v:587`), `replay_preserves_theory_admission` (`TheoryAdmission.v:855`) | `prop_resolve_identity_deterministic`, `theory_unavailable_fails_each_config_read`, `reified_factory_theory_argument` |
| TH-4 | `theory_gate_validated` (`SpaceFactory.v:2664`) | `prop_theory_gate`, `theory_unknown_name_suggestion`, `theory_builtin_args_rejected`, `reified_factory_theory_gate` |
| TH-5 | `fail_closed` (`TheoryAdmission.v:398`), `replay_preserves_theory_admission` (`TheoryAdmission.v:855`) | `prop_theory_fail_closed`, `prop_replay_preserves_theory_admission`, `theory_refuted_value_aborts_before_staging`, `theory_undetermined_budget0_aborts`, `theory_admission_precedes_any_staging` |
| TH-6 | `theory_refusal_is_guard_refusal` (`Match.v:797`) | `prop_theory_refusal_is_guard_refusal`, `space_guard_match`, `space_guard_match_refusal_is_a_guard_refusal`, `space_theory_admission`, `space_theory_admission_vectordb` |
| TH-8 | `usage_cache_transparent` (`TheoryAdmission.v:475`), `builtin_decidable_structural` (`TheoryAdmission.v:254`) | `prop_theory_usage_cache_transparent` |
| TH-9 | `fail_closed` (`TheoryAdmission.v:398`) | `theory_nested_commit_guard` |
| TH-10 | None | `theory_nested_commit_guard`, `space_guard_match_refusal_is_a_guard_refusal`, `theory_undetermined_budget0_aborts` |
| AR-1, AR-3, VE-1, VE-3 | `fixed_array_allocates_at_most_size` (`OuterStorage.v:326`), `vector_index_is_counter` (`VectorStore.v:184`) | `prop_fixed_array_allocates_at_most_size`, `prop_vector_index_is_counter` |
| AR-2, VE-2 | `hashmap_get_put_other` (`HashMapStore.v:256`), `hashmap_iteration_permutation_invariant` (`HashMapStore.v:211`) | `prop_hashmap_get_put_other`, `prop_hashmap_iteration_permutation_invariant` |
| AR-4, VE-4, AL-2 | `fixed_array_indices_sequential` (`OuterStorage.v:358`), `cyclic_array_index_mod_size` (`OuterStorage.v:389`), `vector_gensym_monotonic` (`VectorStore.v:219`) | `prop_fixed_array_indices_sequential`, `prop_cyclic_array_index_mod_size`, `prop_vector_gensym_monotonic` |
| AL-3 | `allocation_batch_atomic` (`OuterStorage.v:415`), `fixed_array_out_of_names_exact` (`OuterStorage.v:343`) | `prop_allocation_batch_atomic`, `prop_fixed_array_out_of_names_exact` |
| AL-4 | `allocator_identities_unique` (`OuterStorage.v:568`) | `prop_allocator_identities_unique` |
| AL-5 | The TLA+ invariants `NoDuplicateIndex` (V9) and `AllocationsRace` (V10) | `prop_no_duplicate_index`, `prop_allocations_race`, `space_allocator_race_conflict` |
| AL-7 | None | None |
| AL-6, AL-8 | None | `reducer_space_routing_allocation_jobs_give_index_names` |
| PP-1, PP-2 | `prefix_key_iff_prefix` (`PathMapPrefix.v:586`), `candidate_order_total` (`PathMapPrefix.v:1016`) | `prop_prefix_key_iff_prefix`, `prop_candidate_order_total` |
| PP-3, PP-4 | None | `the_depth_cap_bounds_channel_paths_and_prefixes`, `pathmaps_and_zippers_are_unsupported_at_any_depth` |
| PP-5 | `reroot_ident` (`PathMapPrefix.v:845`), `reroot_compose` (`PathMapPrefix.v:852`), `fips_example` (`PathMapPrefix.v:961`) | `prop_reroot_ident`, `prop_reroot_compose`, `prop_unit_shift`, `fips_example` |
| PP-6 | `reroot_injective` (`PathMapPrefix.v:924`) | `prop_head_adapter_roundtrip`, `prop_reroot_injective` |
| PS-1 | `prefix_contact_anchored` (`PathMapPrefix.v:1962`) | `the_path_channels_are_storage_channels_of_the_space`, `the_token_is_the_space_counter_and_the_counter_of_every_path` |
| PS-2 | `path_element_rules` (`PathMapPrefix.v:1469`) | `prop_path_element_rules`, `check_key_follows_the_path_rules`, `gensym_names_root_a_private_subtree` |
| PS-3 | `marker_record_roundtrip` (`PathMapPrefix.v:1362`), `marker_invariant_preserved` (`PathMapPrefix.v:2574`), the TLA+ invariant `MarkerCount` (V24) | `prop_marker_record_roundtrip`, `prop_marker_invariant_preserved`, `marker_random_states_differ_by_depth_and_follow_the_path_marker_purpose` |
| PS-4 | `vehicle_carries_payload` (`PathMapPrefix.v:1396`), `delivery_vehicle_single_channel` (`PathMapPrefix.v:1925`) | `prop_vehicle_carries_payload`, `a_vehicle_is_the_marker_followed_by_the_payload` |
| PS-5 | `candidate_order_total` (`PathMapPrefix.v:1016`), `no_match_remains` (`PathMapPrefix.v:2394`) | `prop_candidates_cover_the_prefix_in_key_order`, `the_fips_paths_deliver_the_exact_path_first_and_rerooted` |
| PS-6 | `no_match_remains` (`PathMapPrefix.v:2394`), the TLA+ invariant `NoMatchRemains` (V23) | `prop_waiter_prefixes_are_most_specific_first`, `the_waiters_of_a_send_are_the_most_specific_first` |
| PS-7 | `delivery_vehicle_single_channel` (`PathMapPrefix.v:1925`), `marker_invariant_preserved` (`PathMapPrefix.v:2574`) | `a_removal_retires_the_record_and_every_other_marker`, `prop_marker_invariant_preserved` |
| PS-8 | `peek_restores_delivered_marker` (`PathMapPrefix.v:2024`) | `prop_marker_invariant_preserved` |
| PS-9 | `token_ord_reentry` (`PathMapPrefix.v:3140`) | `the_token_is_the_space_counter_and_the_counter_of_every_path` |
| PS-10 | `prefix_contact_anchored` (`PathMapPrefix.v:1962`), the TLA+ invariant `MergeDetectsPrefixContact` (V25) | `the_path_channels_are_storage_channels_of_the_space` |
| HS-1 | `hashmap_get_put_other` (`HashMapStore.v:256`) | `space_hashset_keys_channels_and_names_are_those_of_the_hashmap_store` |
| HS-2, HS-3 | `hashset_unit_rules` (`HashMapStore.v:378`) | `prop_hashset_unit_rules`, `reified_hashset_payload_not_empty`, `reified_hashset_pattern_not_empty`, `reified_hashset_guards`, `space_engine_hashset_families_take_units_only`, `space_hashset_accepts_exactly_the_empty_payload`, `space_hashset_accepts_exactly_the_empty_pattern_list`, `pattern_enforcement_hashset_rows` |
| HS-4 | None | `reified_hashset_joins`, `reified_hashset_pattern_not_empty` |
| HS-5 | `hashset_unit_rules` (`HashMapStore.v:378`) | `reified_hashset_unit_sends`, `reified_hashset_disciplines`, `reified_hashset_head_order`, `space_engine_hashset_families_take_units_only` |
| HS-6 | `qualifier_matrix` (`SpaceFactory.v:444`), the TLA+ invariant `QualifierSupport` (V6) | `reified_hashset_seq_only`, `reified_hashset_absent_unit_waits`, `reducer_qualifier_matrix`, `reified_factory_hashset_takes_only_seq`, `pattern_enforcement_one_deploy_unsupported_pairs_reject` |
| HS-7 | `registered_families_complete` (`SpaceFactory.v:1508`) | `reified_hashset_factory_params`, `space_factory_families_registered`, `p7_system_channels_have_the_table_values` |
| BG-1 | `bag_visit_order_canonical` (`DataCollection.v:272`), `waiter_visit_order_canonical` (`ContinuationCollection.v:375`) | `prop_bag_visit_order_canonical`, `prop_bag_waiter_visit_order_canonical` |
| BG-2, BG-3 | `bag_consume_first_spatial_match` (`DataCollection.v:476`), `guard_once_greedy_like_head` (`Match.v:687`) | `prop_bag_consume_first_spatial_match`, `prop_engine_guard_checked_once_as_the_host_checks_it` |
| BG-4 | `bag_multiplicity_preserved` (`DataCollection.v:594`), `bag_removal_keeps_equal_duplicate` (`DataCollection.v:613`), `bag_persistent_match_not_removed` (`DataCollection.v:571`) | `prop_bag_multiplicity_preserved`, `prop_bag_removal_keeps_equal_duplicate` |
| BG-5, BG-6 | `bag_peek_restore_is_host_second_send` (`DataCollection.v:761`), `peek_restore_equals_host_reproduce` (`GenericRSpace.v:1182`), the TLA+ invariant `PeekRestoresRecord` (V8) | `prop_bag_charges_equal_host`, `space_disciplines_bag_peek_restores_record` |
| BG-7 | `scan_reissue_identity_stable` (`GenericRSpace.v:1327`) | `prop_engine_scan_reissue_keeps_identity` |
| BG-8 | None | None |
| CL-1 | `cell_capacity_one` (`CellDiscipline.v:672`), the TLA+ invariant `CellCapacity` (V7) | `prop_cell_capacity_one`, `space_disciplines_cell_second_produce_occupied` |
| CL-2, CL-3 | `cell_capacity_one` (`CellDiscipline.v:672`) | `space_disciplines_cell_every_operation_bumps_counter`, `space_disciplines_cell_branch_writes_race_on_the_counter` |
| CL-4 | `cell_restore_never_occupied` (`CellDiscipline.v:858`) | `prop_cell_restore_never_occupied` |
| CL-5 | `cell_reentry_as_fresh` (`CellDiscipline.v:889`) | `prop_cell_reentry_as_fresh` |
| RQ-1 to RQ-3 | `query_bind_routes_its_channel` (`SpaceRefs.v:1898`) | `prop_query_bind_routes_inner_channel`, `prop_query_source_routes_inner_channel` |
| SK-1 | `stack_head_is_max_ord` (`StackDiscipline.v:563`), `stack_head_blocks` (`StackDiscipline.v:1355`) | `prop_stack_head_is_max_ord` |
| SK-2 | `stack_reentry_at_lifo_place` (`StackDiscipline.v:1451`), `stack_reissue_keeps_ord` (`StackDiscipline.v:1583`), the TLA+ invariant `ReissueKeepsOrd` (V14) | `prop_stack_reissue_keeps_ord_any_schedule` |
| SK-3, SK-4 | `stack_produce_preserves_inv` (`StackDiscipline.v:1050`), `stack_settle_keeps_unspent_records` (`StackDiscipline.v:2158`), `stack_peek_restore_needs_no_settle` (`StackDiscipline.v:1412`), the TLA+ invariants `StackNoPendingMatch` (V12) and `NoRecordLost` (V13) | `prop_stack_no_pending_match_any_schedule` |
| SK-5, SK-6 | `stack_settle_terminates` (`StackDiscipline.v:1966`), the TLA+ invariant `TxnFiresBounded` (V15) | `prop_stack_txn_fires_bounded_at_the_cap`, `prop_stack_settle_bounded_any_schedule`, `space_stack_plan_after_a_full_settle_reissues_the_operation` |
| SK-7 | `stack_lifo` (`StackDiscipline.v:1262`), the TLA+ invariant `LifoOrder` (V11) | `prop_stack_lifo_order_any_schedule` |
| ST-1, ST-2 | `set_key_injective` (`SetDiscipline.v:303`) | `prop_set_key_injective`, `space_set_discipline_key_length_prefix_no_collision` |
| ST-3 | `set_view_dedups_equal_pars` (`SetDiscipline.v:710`) | `prop_set_view_dedups_equal_pars`, `space_set_discipline_duplicates_stay_distinct_records` |
| ST-4, ST-5 | `set_consume_retires_class` (`SetDiscipline.v:798`), `set_retire_comm_lines_up` (`SetDiscipline.v:878`) | `prop_set_consume_retires_class`, `prop_set_retire_comm_lines_up` |
| ST-6 | `set_produce_fire_retires_stored_class` (`SetDiscipline.v:1157`), the TLA+ invariant `SetClassRetired` (V6) | `prop_set_produce_fire_retires_stored_class`, `prop_set_class_retired_any_schedule`, `space_set_discipline_guarded_waiter_then_equal_send_retires_class` |
| ST-7 | `set_peek_restores_representative_only` (`SetDiscipline.v:1211`) | `prop_set_peek_restores_representative_only`, `space_set_discipline_peek_restore_reoffer_retires_class` |
| ST-8 | `set_membership_full_compare_on_equal_hash` (`SetDiscipline.v:1280`) | `prop_set_membership_full_compare_on_equal_hash` |
| ST-9 | `scan_reissue_identity_stable` (`GenericRSpace.v:1327`), `set_retirements_race` (`CounterConflict.v:1994`), `unordered_set_writes_commute` (`CounterConflict.v:2026`), `park_always_adds` (`ContinuationCollection.v:352`), `fire_remove_one_copy` (`ContinuationCollection.v:307`) | `space_set_discipline_persistent_reissue_keeps_identity`, `space_set_discipline_equal_receives_stay_two_waiters`, `prop_set_retirements_race`, `prop_unordered_set_writes_commute`, `space_collection_conflicts_set_retirements_race`, `space_collection_conflicts_set_writes_merge` |
| ST-10 | None | `space_set_discipline_deep_term_is_a_member` |
| PQ-1 | `pq_level_order` (`PriorityQueue.v:868`), `pq_unprioritized_lowest` (`PriorityQueue.v:892`), the TLA+ invariant `PqLevelOrder` (V17) | `prop_pq_level_order`, `space_disciplines_pq_ascending_levels`, `space_disciplines_pq_unprioritized_lowest` |
| PQ-2, PQ-4 | `pq_restricted_waiter_in_level_queue` (`PriorityQueue.v:1926`), `pq_unrestricted_first_matching_level` (`PriorityQueue.v:1948`), `pq_fifo_within_level` (`PriorityQueue.v:2156`), `pq_head_blocks_within_level` (`PriorityQueue.v:2329`) | `prop_pq_fifo_order_any_schedule`, `space_disciplines_pq_restricted_waiter_waits_in_level_queue`, `space_disciplines_pq_head_blocks_within_level` |
| PQ-3 | `pq_no_level_storage` (`PriorityQueue.v:3908`), `datum_priority_slot_roundtrip` (`RecordEnvelope.v:1527`), `continuation_policy_slot_roundtrip` (`RecordEnvelope.v:1563`) | `prop_pq_no_level_storage`, `prop_pq_record_slots_roundtrip` |
| PQ-5, PQ-8 | `pq_settle_oldest_first` (`PriorityQueue.v:1904`), `pq_settle_order_matters` (`PriorityQueue.v:4086`), `pq_produce_preserves_inv` (`PriorityQueue.v:1395`), `pq_without_settle_breaks_inv` (`PriorityQueue.v:4007`), the TLA+ invariants `PqOldestFirst` (V18) and `PqNoPendingMatch` (V19) | `prop_pq_oldest_first_any_schedule`, `prop_pq_no_pending_match_any_schedule`, `space_disciplines_pq_older_waiter_wins` |
| PQ-6 | `pq_consume_preserves_inv` (`PriorityQueue.v:1409`), `pq_unrestricted_first_matching_level` (`PriorityQueue.v:1948`) | `prop_pq_no_pending_match_any_schedule`, `space_disciplines_pq_guarded_unrestricted_receive_parks` |
| PQ-7 | `pq_peek_restores_head` (`PriorityQueue.v:2491`), `pq_settle_keeps_unspent_records` (`PriorityQueue.v:2869`), the TLA+ invariant `NoRecordLost` (V20) | `space_disciplines_pq_peek_restores_head`, `space_disciplines_pq_produce_peek_waiter_reoffers` |
| PQ-9 | `pq_priority_domain` (`PriorityQueue.v:3735`) | `prop_pq_priority_domain`, `space_disciplines_pq_priorities_bound_rejects`, `space_disciplines_pq_priority_param_type_checked` |
| PQ-10 | `pq_settle_terminates` (`PriorityQueue.v:3186`), `pq_reissue_takes_level_fifo_place` (`PriorityQueue.v:2678`), `pq_reentered_waiter_keeps_seniority` (`PriorityQueue.v:2721`), the TLA+ invariants `TxnFiresBounded` (V22) and `ReissueKeepsOrd` (V21) | `prop_pq_txn_fires_bounded_at_the_cap`, `prop_pq_reissue_keeps_ord_any_schedule` |
| JN-1 | None | `space_joins_cross_space_join_aborts`, `space_joins_default_and_space_join_aborts`, `reducer_space_routing_agent_gate` |
| JN-2 | `plan_then_lock_stable` (`JoinCascade.v:5935`) | `prop_plan_then_lock_covers_every_staged_channel`, `space_joins_phase_b_locks_the_closure_once`, `space_joins_classification_fires_as_check_joins` |
| JN-3 | `join_repeated_channel_distinct_records` (`JoinCascade.v:1455`), `bind_permutation_restores_order` (`JoinCascade.v:2359`), `continuation_v2_roundtrip` (`RecordEnvelope.v:1755`), the TLA+ invariant `NonPersistentBoundOnce` (V28) | `prop_join_nonpersistent_record_binds_once`, `prop_bind_permutation_restores_order`, `prop_continuation_v2_roundtrip`, `space_joins_persistent_record_binds_two_positions`, `space_joins_bind_order_restored_for_body`, `space_joins_multi_ord_envelope_roundtrip` |
| JN-4 | None | `space_joins_peek_join_restores_stored_candidates`, `space_joins_reissued_join_keeps_bind_ords` |
| JN-5 | `cascade_bumps_touched_counters` (`JoinCascade.v:4268`), `join_reissue_keeps_bind_ords` (`JoinCascade.v:4342`), the TLA+ invariants `TouchedCountersBumped` (V34) and `ReissueKeepsBindOrds` (V33) | `prop_cascade_bumps_touched_counters`, `prop_join_reissue_keeps_bind_ords`, `space_joins_multi_ord_envelope_roundtrip`, `space_joins_reissued_join_keeps_bind_ords` |
| JN-6, JN-7 | `join_fires_heads_only` (`JoinCascade.v:3422`), the TLA+ invariant `JoinFiresHeadsOnly` (V27) | `prop_join_fires_heads_only`, `space_joins_queue_heads_only`, `space_joins_stack_heads_only`, `space_joins_pq_heads_only`, `space_joins_cell_join` |
| JN-8 | `join_search_is_head_greedy` (`JoinCascade.v:1679`), `greedy_join_can_miss_assignment` (`JoinCascade.v:1556`) | `prop_join_search_is_head_greedy`, `prop_greedy_join_limit`, `space_joins_bag_greedy`, `space_joins_set_classes`, `space_joins_guard_checked_once_after_all_binds` |
| JN-9 | `join_produce_search_agrees_with_head` (`JoinCascade.v:2082`), `join_incoming_binds_once` (`JoinCascade.v:1357`), the TLA+ invariant `IncomingHeld` (V29) | `prop_join_produce_search_agrees_with_head`, `prop_join_incoming_held`, `space_joins_incoming_binds_once` |
| JN-10 | `cascade_terminates` (`JoinCascade.v:4709`), `cascade_order_independent` (`JoinCascade.v:3356`), `lift_reoffer_equals_direct_comm` (`JoinCascade.v:3788`), the TLA+ invariant `CascadeMeasureDecreases` (V30) | `prop_cascade_terminates_any_schedule`, `prop_cascade_order_independent`, `prop_lift_reoffer_equals_direct_comm`, `prop_cascade_measure_decreases`, `space_joins_cascade_after_produce`, `space_joins_cascade_after_consume`, `space_joins_cascade_order_independent`, `space_joins_set_join_cascade_fires_exposed_waiter` |
| JN-11 | `join_set_bind_retires_class` (`JoinCascade.v:3185`) | `prop_join_set_bind_retires_class`, `space_joins_set_bind_retires_class` |
| JN-12 | `peek_join_restores_stored_candidates` (`JoinCascade.v:5368`), the TLA+ invariant `NoRecordLost` (V32) | `prop_peek_join_restores_stored_candidates`, `prop_no_record_lost_any_schedule`, `space_joins_peek_join_restores_stored_candidates`, `space_joins_produce_side_peek_reproduces_in_receipt_order` |
| JN-13 | `join_txn_fires_bounded` (`JoinCascade.v:4854`), the TLA+ invariant `TxnFiresBounded` (V31) | `prop_join_txn_fires_bounded_at_the_cap`, `space_joins_txn_fires_bounded_at_the_cap`, `space_joins_cascade_round_cap_reissues_settle`, `space_joins_cap_carries_pending_second_sends`, `space_joins_settle_before_cap_resumes_the_operation` |
| JN-14 | `cascade_restores_inv` (`JoinCascade.v:7442`), the TLA+ invariant `QuiescentNoPendingMatch` (V26) | `prop_cascade_restores_inv_any_schedule`, `prop_quiescent_no_pending_match_any_schedule`, `prop_join_engine_agrees_with_drivers_without_joins` |
| JN-15 | `join_ops_race_on_every_counter` (`CounterConflict.v:1949`) | `prop_join_ops_race_on_every_counter`, `space_collection_conflicts_join_ops_race_all_counters`, `space_collection_conflicts_unrelated_collections_merge`, `space_collection_conflicts_bag_join_potential_comm`, `space_joins_persisted_waiter_check3_conflict`, `reified_p5c_only_user_joins_persist` |
| NE-1 | The TLA+ invariant `VerdictAgreement` of `RiggedSpaceReplayOrder.tla` in its scenario `refuse` (rule R7, [decision 157](decision-register.md#decision-157)) | `space_send_and_receive_charge_the_host_schedule`, `space_errors_have_their_class_and_cost`, `reducer_space_costs`, `refused_hold_with_a_program_fire_stores_the_send`, `refused_hold_without_a_program_fire_stores_the_anchor_alone`, `racing_jobs_hold_one_wallet_once` |
| NE-2 | None | `prop_attach_warm_cold_cost_equal`, `space_attach_cost`, `space_attach_warm_cold_cost_equal`, `reducer_attach_costs` |
| NE-3 | The TLA+ invariants `Agreement`, `ExactRows`, `VerdictAgreement` and `RecordComplete` of `RiggedSpaceReplayOrder.tla` ([decision 156](decision-register.md#decision-156)) | `replay_order_every_permutation_reaches_the_play_root`, `replay_order_reverse_play_order_parks_and_wakes`, `space_queue_replay_equal`, `space_queue_replay_equal_handle_calls`, `space_queue_replay_peek_and_parked`, `space_queue_replay_reporting_equal`, `space_queue_out_of_phlo_at_each_charge_class_replays_equal`, `space_queue_out_of_phlo_sweep_replays_equal`, `replay_record_that_ends_after_a_stored_anchor_ends_normally`, `replay_record_that_ends_after_another_row_cuts_the_job`, `replay_cut_at_a_comm_row_commits_the_io_row_of_a_consume`, `replay_cut_at_a_comm_row_commits_the_io_row_of_a_produce`, `space_rigged_replay_equal_hashmap`, `space_cross_block_replay` |
| NE-4 | The TLA+ invariants `NoStall` and `NoFailClosed` and the property `Progress` of `RiggedSpaceReplayOrder.tla` | `space_queue_replay_divergence_typed`, `space_queue_replay_swapped_events_fail`, `replay_order_dormant_ticket_fails_check_replay_data`, `replay_order_cut_ticket_fails_check_replay_data`, `replay_reports_a_dormant_ticket_until_the_next_rig`, `order_state_keeps_dormant_and_cut_tickets_for_the_report`, `replay_order_pooled_replay_starts_clean_after_rig`, `space_queue_pooled_replay_runtime_starts_clean` |
| NE-5 | The TLA+ invariants `InOrderUse`, `LinearWakes` and `CoverageHolds` of `RiggedSpaceReplayOrder.tla` | `replay_order_parked_job_wakes_after_its_predecessor_commits`, `replay_order_stale_ticket_retries_at_park`, `replay_order_locate_takes_the_earliest_candidate_of_the_job`, `replay_order_need_counts_only_the_locked_channels`, `replay_order_reverse_chain_stays_linear`, `order_state_wakes_a_parked_job_when_its_predecessors_commit`, `order_state_park_retries_when_the_predecessors_committed_first`, `order_state_gives_a_join_comm_to_its_trigger_only`, `replay_parks_a_consume_fire_until_its_stored_produce_commits` |
| DT-1 | The evidence of rules QD-1, SK-1, PQ-4, BG-1, ST-3, VD-4 and PS-5, and `candidate_order_total` (`PathMapPrefix.v:1016`) | `example_determinism_demo`, and the tests of those rules |
| DT-2 | The evidence of rules OC-1 to OC-3, AL-1 to AL-5, QD-9, SM-1 and HM-4 | The tests of those rules |
| DT-3 | `RiggedSpaceReplayOrder.tla` (`NoStall`, `NoFailClosed`, `Agreement` and `ExactRows`, [decision 156](decision-register.md#decision-156)) | `space_racing_replay_agrees_with_play`, `space_racing_replay_completes_every_row`, `replay_order_every_permutation_reaches_the_play_root` |
| DT-4 | The evidence of rules SM-8 and SM-8a, and `bincode_bytes_unchanged_field_free` (`SyntaxFields.v:2088`) | `space_queue_observer_parity`, `space_send_and_receive_charge_the_host_schedule`, `reducer_space_costs`, `a_send_without_params_keeps_the_legacy_bytes`, `a_new_without_space_types_keeps_the_legacy_bytes`, `state_hash_after_fixed_rholang_term_execution_should_be_hash_fixed_without_hard_fork` |
| DT-5 | The evidence of rules NE-1 and NE-3 | `determinism_replay_trace_root_is_pinned`, `n9_run_twice_assert_canonical_equal` |
| DT-6 | `coverage_commit` (`EventCorrelation.v:8131`) | `space_event_coverage_debug_assert`, `space_event_coverage_names_dropped_channels`, `space_determinism_merge_trace_roots_are_pinned` |
| DT-7 | The evidence of rules QF-2 and NE-2 | `space_attach_warm_cold_cost_equal`, `space_restart_rehydrate_three_processes` |
| DT-8 | `host_runtime_runs_spaces` (`SpaceRefs.v:1540`), and the evidence of rules NE-1 and QF-8 | `reified_sweep_runs_at_each_casper_entry_point` |
| VD-1 | `vectordb_params_validated` (`SpaceFactory.v:2451`) | `prop_vectordb_params_validated`, `reified_factory_gate_9_needs_the_default_qualifier_and_an_indexed_metric` |
| VD-2 | None | `space_vectordb_payload_is_the_vector_by_default`, `space_vectordb_peek_restores_records_with_their_embedding`, `space_native_vectors_every_kind_enters_exactly` |
| VD-3 | None | `space_vectordb_errors_have_their_codes`, `space_vectordb_source_errors_have_their_codes`, `space_vectordb_fixed_point_and_rational_thresholds` |
| VD-4 | `cosine_squared_form_iff` (`Similarity.v:412`), `cosine_order_squared_form` (`Similarity.v:471`), `euclidean_radius_squared_form` (`Similarity.v:545`), `binary_laws` (`Similarity.v:1042`), `selection_total_order` (`Similarity.v:1169`) | `prop_selection_order_is_a_strict_total_order`, `space_vectordb_bounds_select_the_eligible_records`, `space_vectordb_ids_keep_only_the_listed_records`, `space_vectordb_binary_metrics_read_binary_vectors_only`, `space_vectordb_lists_without_a_vector_keep_the_canonical_order`, `space_similarity_topk_reference_cases_through_the_space`, `space_hash_collision_tie_duplicates_are_interchangeable`, `space_hash_collision_tie_forced_equal_source_hashes_select_one_value` |
| VD-5 | `topk_deterministic` (`Similarity.v:1199`) | `prop_topk_is_deterministic`, `space_vectordb_single_mode_takes_the_best_record`, `space_vectordb_guard_refusal_parks_until_a_worse_record_passes`, `space_vector_discipline_restart_keeps_values_ties_and_order` |
| VD-6 | `list_selection_deterministic` (`Similarity.v:1278`) | `prop_vectordb_list_is_ordered_and_complete`, `space_vectordb_list_mode_delivers_one_list_in_selection_order`, `rspace_list_random_state_zero_one_and_two_members` |
| VD-7 | the TLA+ invariant `ListAtomic` (W2) | `prop_vectordb_list_fires_are_atomic`, `space_vectordb_ce1_list_waiter_fires_with_the_incoming_datum` |
| VD-8 | `vdb_txn_bounded` (`VectorDbDiscipline.v:924`), the TLA+ invariant `CascadeTerminates` (W4) | `prop_vectordb_transactions_are_bounded`, `space_vectordb_list_cascade_carries_at_the_cap` |
| VD-9 | `vdb_no_record_lost` (`VectorDbDiscipline.v:1082`), the TLA+ invariant `PeekConservation` (W3) | `prop_vectordb_records_are_conserved`, `space_vectordb_cascade_peek_restores_the_lifted_member` |
| VD-10 | `vdb_no_pending_match` (`VectorDbDiscipline.v:662`), `vdb_list_needs_cascade` (`VectorDbDiscipline.v:1311`), the TLA+ invariant `QuiescentNoPendingMatch` (U1) | `prop_vectordb_no_pending_match`, `space_vectordb_ce2_removal_cascade_fires_the_list_waiter` |
| VD-11 | `vdb_join_removal_exposes_nothing` (`VectorDbDiscipline.v:781`) | `space_vectordb_join_binds_each_position_by_its_query`, `space_vectordb_list_mode_in_a_join_fails`, `space_vectordb_join_waiter_fires_on_an_eligible_send` |
| VD-12 | `capped_writes_soft_bound` (`CounterConflict.v:2385`) | `prop_vectordb_capacity_soft_bound`, `space_collection_conflicts_vectordb_capacity_soft_bound`, `prop_vectordb_writes_commute`, `space_vectordb_capacity_bounds_records_not_waiters` |
| VD-13 | `squared_forms_embed` (`Similarity.v:1000`), `root_midpoint_nearest` (`VectorOps.v:367`) | `prop_dyadic_and_rational_kernels_agree`, `space_vectordb_scores_are_the_correctly_rounded_exact_scores`, `tensor_square_roots_are_correctly_rounded`, `space_similarity_topk_reference_cases_through_the_space` |
| VD-14 | None | `space_native_vectordb_errors_reproduce`, `space_native_vectordb_cascade_carries_at_the_cap` |
| SP-1 | None | `vector_ops_params_and_persistent_sends_abort`, `vectordb_embed_and_ann_reject_params_and_persistent_sends` |
| SP-2 | `vector_replies_exact` (`VectorOps.v:264`), `root_midpoint_nearest` (`VectorOps.v:367`), `dot_laws` (`Similarity.v:658`), `distance_laws` (`Similarity.v:745`) | `prop_vector_ops_agree_with_an_exact_oracle`, `prop_vector_ops_float_inputs_give_floats`, `prop_vector_ops_roots_are_correctly_rounded`, `vector_ops_failures_reply_their_codes` |
| SP-3 | None | `vectordb_embed_replies_and_codes` |
| SP-4 | None | `vectordb_ann_replies_and_codes`, `vectordb_ann_ids_feed_the_exact_query` |
| SP-5 | the TLA+ invariant `ConsensusIndependentOfMirror` (W5), the TLA+ invariant `AdvisoryRecorded` (W6) | `vectordb_embed_replay_equal`, `vectordb_ann_replay_equal`, `vectordb_replay_delivers_the_record_without_a_check`, `vectordb_replay_rejects_a_call_without_its_record`, `prop_vectordb_services_replay_reproduces_the_recorded_outputs` |
| SP-6 | None | `vectordb_config_reports_the_mirror` |
| MR-1 | the TLA+ invariant `NetWritesExact` (W9) | `prop_mirror_capture_net_writes_are_the_change`, `mirror_capture_net_writes_follow_the_first_and_the_last_event`, `mirror_rule_e_coalesces` |
| MR-2 | the TLA+ invariant `OnePublicationPerCommit` (W14) | `mirror_batch_of_writes_keeps_the_record_id_order`, `mirror_publishes_each_commit_of_a_deploy_in_order` |
| MR-3 | the TLA+ invariant `ReplayNeverPublishes` (W13), the TLA+ invariant `OnePublicationPerCommit` (W14) | `prop_mirror_tracks_the_writes_of_every_play`, `mirror_publishes_a_successful_deploy`, `mirror_publishes_the_commits_of_a_failed_deploy`, `mirror_exploratory_evaluation_publishes_its_commits`, `mirror_replay_publishes_nothing` |
| MR-4 | the TLA+ invariant `PublishNeverWaits` (W10) | `prop_mirror_writer_applies_the_accepted_batches`, `mirror_never_blocks_deploy`, `mirror_writer_applies_batches_in_publication_order`, `mirror_writer_retries_a_failed_batch`, `mirror_writer_drops_a_failed_batch`, `mirror_writer_drops_a_batch_that_finds_the_queue_full` |
| MR-5 | the TLA+ invariant `OnePublicationPerCommit` (W14) | `prop_mirror_tracks_the_writes_of_every_play`, `mirror_exploratory_evaluation_publishes_its_commits` |
| MR-6 | None | `prop_mirror_tracks_the_writes_of_every_play` |
| MR-7 | None | `vectordb_services_default_to_unavailable` |
| AG-1 to AG-4 | `agent_ref_requires_write_flag` (`SpaceRefs.v:1297`), the TLA+ invariants `RoutingIsolation` (A11), `SystemChannelsDefault` (A12) and `HandleUnwrapExact` (A14) | `prop_agent_ref_requires_write_flag`, `prop_routes_follow_the_owner_of_the_channel`, `prop_space_ref_unwraps_one_bundle`, `agent_reference_not_writable_rejected`, `agent_use_and_new_follow_the_write_rule` |
| TS-1 to TS-3, R7A-1 | `r7_agent_reply_bundle_exact` (`SpaceRefs.v:1010`) | `prop_r7_agent_reply_bundle_exact`, `user_agent_send_calls_the_agent`, `user_agent_reply_reaches_the_agent`, `agent_xlate_bang_bang_rejected`, `user_agent_errors_params` |
| TR-1 to TR-8 | `offsets_partition` (`AgentTranslation.v:226`), `env_keys_disjoint_union` (`AgentTranslation.v:324`), `body_equivalence` (`AgentTranslation.v:401`), `guard_fold_sound` (`AgentTranslation.v:596`), `matcher_sound_complete` (`AgentTranslation.v:650`), `matcher_state_roundtrip` (`AgentTranslation.v:783`), the TLA+ invariants `JoinSameSpace` (A13) and `BodyAtMostOnceLinear` (A16) | `prop_body_equivalence`, `prop_matcher_sound_complete`, `prop_guard_fold_sound`, `prop_receive_joins_one_space`, `prop_linear_body_runs_at_most_once`, `agent_xlate_join_two_matchers`, `agent_xlate_guard_span_rejected`, `agent_xlate_cross_space_join_rejected`, `user_agent_errors_query`, `user_agent_errors_pattern_too_deep` |
| HC-1 to HC-3 | `matcher_state_roundtrip` (`AgentTranslation.v:783`) | `agent_wrapper_forwards_to_native`, `space_handle_methods_consume_rejects_foreign_matcher` |
| TN-1 to TN-5 | `tag_untag_id` (`SpaceRefs.v:1066`), `resume_binds_innermost` (`AgentTranslation.v:914`) | `prop_tag_untag_id`, `prop_resume_binds_innermost`, `user_agent_new_binding_order_matches_native`, `agent_gensym_calls_have_distinct_states`, `agent_never_replies_pending_replay_equal` |
| ASO-1 to ASO-3 | The TLA+ invariants `NoMatchRemains` (A17) and `ReplayEquivalence` (A15) | `prop_reference_agent_keeps_no_pending_match`, `prop_agent_space_replay_reproduces_play`, and the cases of the conformance kit `rholang/tests/reified_agent_conformance.rs` |
| RG-1 | None | `space_kind_registry_holds_the_wired_families`, `space_kind_check_names_a_factory_with_another_urn`, `space_kind_check_names_a_reserved_op`, `space_kind_check_names_two_channels_with_one_op`, `space_kind_check_names_an_alias_that_repeats_a_urn`, `space_kind_check_names_an_alias_outside_the_space_urns`, `space_kind_check_names_a_schema_key_without_a_rule`, `a_kind_registered_in_a_test_plugs_into_the_registry` |
| RG-2 | None | `kind_ops_are_the_free_ops` |
| RG-3 | None | `space_family_channel_derives_the_urn_of_the_family`, `the_alias_creates_a_space_of_the_family_with_its_derived_config_entry` |
| RG-4 | None | `the_alias_creates_a_space_of_the_family_with_its_derived_config_entry`, `vectordb_config_reports_the_mirror` |
| QW-1 | None | `space_kind_registry_holds_the_wired_families`, `a_join_takes_one_query_bind`, `pathmap_source_refuses_the_query_window` |
| QW-2 | None | `a_single_query_takes_the_nearest_record_of_its_range`, `a_query_selects_no_record_without_a_key`, `a_query_window_without_steps_fails_closed`, `space_window_steps_fail_closed_by_default`, `the_proof_kind_passes_the_kind_kit` |
| QW-3 | None | `a_query_with_a_refused_value_fails_before_any_staging`, `a_join_with_a_refused_query_value_parks_no_waiter` |
| QW-4 | None | `a_single_query_takes_the_nearest_record_of_its_range`, `a_parked_query_keeps_its_policy_and_a_later_send_fires_it`, `a_join_takes_one_query_bind`, `the_block_join_binds_a_query_over_the_stored_state` |
| QW-5 | None | `a_list_bind_in_a_join_is_refused`, `a_send_that_completes_the_list_fires_a_parked_list_query`, `a_take_that_changes_the_list_fires_a_parked_list_query`, `rspace_list_random_state_zero_one_and_two_members` |
| QW-6 | None | `a_list_query_retires_its_members`, `list_offer_keeps_the_place_of_the_element` |
| ER-1, ER-2 | None | `a_single_query_takes_the_nearest_record_of_its_range`, `a_single_query_selects_the_same_records_beside_a_waiting_join`, `play_and_rigged_replay_give_equal_rows` |
| CC-1 to CC-3 | None | `a_commit_publishes_once_in_play_and_never_in_rigged_replay`, `an_alias_of_a_kind_family_names_the_factory_of_its_family`, `join_group_fire_captures_its_datum_in_the_mirror`, `mirror_replay_publishes_nothing` |
| CC-4 | None | `a_commit_publishes_once_in_play_and_never_in_rigged_replay`, for the read through a recorded process. No test can show that no plan reads a derived value. |
| KH-1, KH-2 | None | `the_plain_process_runs_in_play_and_in_rigged_replay`, `a_call_with_a_wrong_argument_count_gets_no_reply`, `a_persistent_send_to_the_plain_process_aborts_the_deploy` |
| KH-3 | None | `a_commit_publishes_once_in_play_and_never_in_rigged_replay`, `a_kind_registered_in_a_test_plugs_into_the_registry`, `a_kind_registered_in_a_test_runs_its_spaces`, `a_recorded_process_replies_and_replays_a_failure` |
| KR-1 | None | The kit checks `check_checkpoint_reset`, `check_cost` and `check_qualifiers` |
| KR-2 | None | The kit check `check_play_replay`, and `play_and_rigged_replay_give_equal_rows` |
| KR-3 | None | `space_store_handle_uncovered_channel_fails_closed`, `space_store_handle_lock_coverage_covers_touched_channels`, `space_store_handle_lock_coverage_holds_the_exact_phase_b_keys`, `space_queue_collection_lock_keys_cover_every_touched_channel`, `pathmap_staging_stays_in_the_lock_keys` |
| KR-4 | None | The kit check `check_cost`, `fire_rounds_follow_the_a10_rule_and_the_cap`, `space_queue_round_cap_reissues_the_rest`, `space_joins_cascade_round_cap_reissues_settle`. No test checks the work of a step that a kind writes. |
| KR-5 | None | `a_commit_publishes_once_in_play_and_never_in_rigged_replay`, `a_kind_registered_in_a_test_plugs_into_the_registry`, `a_kind_registered_in_a_test_runs_its_spaces`, `the_plain_process_runs_in_play_and_in_rigged_replay`, `a_recorded_process_replies_and_replays_a_failure`. No test can show that a plan calls no service. |
| KR-6 | None | No test of a kind checks this rule. The `casper` tests `empty_state_hash_should_be_the_same_as_hard_coded_cached_value` and `state_hash_after_fixed_rholang_term_execution_should_be_hash_fixed_without_hard_fork` protect it for the node. |
| KR-7 | None | No test checks this rule. |
| KR-8 | None | `kind_ops_are_the_free_ops`, `space_family_channel_derives_the_urn_of_the_family`, `space_kind_check_names_a_factory_with_another_urn`, `space_kind_check_names_a_reserved_op`, `space_kind_check_names_two_channels_with_one_op`, `space_kind_check_names_an_alias_that_repeats_a_urn`, `space_kind_check_names_an_alias_outside_the_space_urns`, `space_kind_check_names_a_schema_key_without_a_rule`, and the kit check `check_registry`. No test compares the op bytes and the names of two releases. |
| KR-9 | None | The kit check `check_merge` |

*Changed by [decision 93](decision-register.md#decision-93): the row DT-3 gave "The evidence of rule NE-5" and the tests `prop_space_key_keeps_one_space_in_one_group` and `space_native_space_key_groups`. Rule DT-3 now states the replay order of decision 92, and those tests do not exist in this tree.*

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the rows NE-1 to NE-5 and DT-3 give the evidence of rigged replay. Before, they gave the Rocq theorems of native replay in `EventCorrelation.v`, the TLA+ invariants `NativeReplayOutcomeEqual` (N5) and `NoHang` of `NativeReplayStall.tla`, and `SpaceReplayOrder.tla`.*

`join_produce_search_agrees_with_head` is a theorem of the search before [decision 118](decision-register.md#decision-118).
The GREEDY part of `prop_join_produce_search_agrees_with_head` runs for a non-persistent $`x`$ only, and the allowed set checks a persistent $`x`$.

No model states the rules OC-4, QD-8, AL-6, AL-8, PP-3, PP-4 and JN-1, because they are checks of limits, of input or of fail-closed rules.
Their tests show each abort.
Rule JN-4 holds by construction, because a normalized receive carries one `persistent` flag and one `peek` flag for all its binds.
The rows AG, TS, TR, HC and TN give the items of [decision 77](decision-register.md#decision-77) that section [6](#6-constructs-that-fail-closed) states.
The obligations ASO-1 to ASO-3 belong to the author of an agent ([agent API 12.3](agent-api.md#123-the-obligations-of-the-agent)), and their row gives the evidence of the reference agent.

No model states the rules of section [12](#12-space-kinds), because [decision 144](decision-register.md#decision-144) adds no formal record of the obligations of a kind.
The kit checks of the rows KR-1 to KR-9 are functions of the [kind kit](glossary.md#kind-kit), in `rholang/tests/support/kind_kit.rs`.
Three tests run the kit: `space_kind_kit_runs_over_each_registered_family`, `a_kind_registered_in_a_test_passes_the_kind_kit` and `the_proof_kind_passes_the_kind_kit`.

[Decision 152](decision-register.md#decision-152) adds the tests of five fail-closed facts of section 12.
They are the faults 1 to 3 of rule RG-1, the refusal of rule QW-1, and one fact of each rule KH-1 to KH-3.
A persistent send to a recorded process aborts the deploy with `PersistentOpCall` at the send, before any service call (rule A21, section [12.5](#125-the-system-processes-of-a-kind)).
The test `a_kind_registered_in_a_test_plugs_into_the_registry` checks that the check of the send aborts a persistent send to a recorded kind process (`rholang/tests/reified_kind_plugin.rs:265-268`).
The test of `embed` and `ann` in the row SP-1 needs the feature `chromadb`.

*Changed by the base change to `ca-canary` ([decision 161](decision-register.md#decision-161)): rule A21 aborts a persistent send to a recorded process at the send. `ca-canary` has no rule P2 of DR-114. Before, the send failed at its fire, and the test of `embed` and `ann` in the row SP-1 checked this failure.*

The handlers of `embed` and `ann` use the reply helpers of rule KH-3, and the tests of the rows SP-3 to SP-5 check those helpers.

## 8. Play and rigged replay

`ca-canary` runs each user deploy in [play](glossary.md#play), and it validates a block with [rigged replay](glossary.md#rigged-replay) ([decision 156](decision-register.md#decision-156)).
Play runs the deploy on the RSpace of the node and records the [event log](glossary.md#event-log) of the deploy.
Rigged replay runs the deploy again on a replay space that the node rigs with that log, the [rigged log](glossary.md#rigged-log).
[Reporting](glossary.md#reporting) is a rigged replay that also reports the events.
The rules of this section apply to every space operation in each mode, and decision 156 names the rules of rigged replay R0 to R7.
The labels NE-1 to NE-5 keep the names that [decision 47](decision-register.md#decision-47) gave them, although `ca-canary` has no native execution.

A space job runs one operation as one [space transaction](glossary.md#space-transaction) with one commit (`rholang/src/rust/interpreter/reified/runtime.rs:240-267`).
The [anchor](glossary.md#anchor) of a job is a consume of the config record that does not peek and changes no state (`rholang/src/rust/interpreter/spaces/anchor.rs:1-44`).
A transaction stages its anchor first, unless its plan declares its own first operation (rule R0, `rholang/src/rust/interpreter/spaces/generic.rs:700-714`).
The first row of a job is its anchor or its declared operation.

A transaction takes its locks in two phases ([decision 94](decision-register.md#decision-94)).
Phase A locks the channels of its own collection, and phase B adds the channels of its join scope.
The [lock-key set](glossary.md#lock-key-set) of the transaction holds the channels of both phases.
CHECK-READY is the step after phase B that locates the first row of the job in the rigged log (`rspace++/src/rspace/space_store_handle.rs:1092-1099`).
In play, CHECK-READY does nothing.

**Rule NE-1: play.** A space transaction of play stages its operations and commits them on the RSpace of the node (`rspace++/src/rspace/rspace/space_play.rs:1-19`).
Each produce or consume row charges as a host operation, in the order of rule SM-8a ([decision 157](decision-register.md#decision-157)).
The job charges the issue of its first row before CHECK-READY, so play and rigged replay make this charge at the same point (`rholang/src/rust/interpreter/reified/charges.rs:126-147`).

Under the v6 meter of play, the commit holds the needs of all COMMs of the transaction in one hold, all or nothing (`rholang/src/rust/interpreter/reified/charges.rs:259-293`).
The seals of the records of each COMM decide which wallets hold its phlo (`rholang/src/rust/interpreter/accounting/rev_stack/seal.rs:283-304`).
A refused hold excludes the last fire of the program, and the job stages again (rule R7).
When no such fire is left, the job stores its anchor alone (`rholang/src/rust/interpreter/spaces/generic.rs:39-43`).
A host error keeps its class, `Inconsistent` gives a `BugFoundError`, and every other space error gives a `ReduceError` (`rholang/src/rust/interpreter/spaces/errors.rs:324-338`).

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): a transaction stages and commits in the play of `ca-canary`, which records the event log. Before, native play recorded one journal row for each staged operation.*

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): each row charges as a host operation, and the v6 meter holds the COMMs. Before, a transaction read its view with plain reads and paid only the observer calls of its operations.*

**Rule NE-2: view charges.** A view load charges nothing, because a view load is no row of the transaction.
A config read runs in a transaction that commits nothing, so it charges nothing too (`rholang/src/rust/interpreter/spaces/generic.rs:3660-3674`).
The charges of a space operation come only from its rows (rule SM-8a), so the charge never depends on cache state ([I-12](decision-register.md#i-12)).

*Changed by [decision 89](decision-register.md#decision-89): before the merge of `4c58a925f`, a metered view load charged its key and the value that it loaded. The charge was the same on a cache hit and on a miss.*

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the charges of an operation come only from its rows. Before, a space operation metered only its COMMs and the bytes that it stored ([decision 89](decision-register.md#decision-89)).*

**Rule NE-3: rigged replay reproduces play.** Rigged replay stages the operations of each space transaction again and follows their recorded rows (`rspace++/src/rspace/replay_rspace/space_replay.rs:1-26`).
It locates a job at the earliest unused log position of its first row (rule R1).
Its staged rows follow the log on the channels of the lock-key set of the transaction (rule R3).

Rigged replay fires only the recorded COMMs, and it never refuses a COMM for funding (rule R5).
Each row charges as in play, and the log of play prices the searches (rule SM-8a).
So replay reaches the errors, the cost and the post-state root of play.

A staging error after CHECK-READY commits the staged rows, or the stored first row, and then fails the deploy (rule R6, [decision 158](decision-register.md#decision-158)).
When the record of a job ends before its last operation, replay commits the rows before that operation and charges its issue.
If the record ended at the COMM row of that operation, replay also commits its IO row, with no store and no fire.
The job then keeps a cut ticket (the [cut rule](glossary.md#cut-rule), `rspace++/src/rspace/space_store_handle.rs:3782-3793`).
A deploy that runs out of phlo in play gives the same error codes and the same cost in replay ([decision 36](decision-register.md#decision-36)).

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): rigged replay follows the rigged log by the rules R0 to R7. Before, native replay staged the same operations, the native backend replayed each one against its journal row, and replay made the observer calls of play.*

**Rule NE-4: fail closed.** In rigged replay, a fire whose COMM differs from its recorded row fails with `ReplayDivergence` (`rspace++/src/rspace/space_store_handle.rs:206-212`).
An IO event that differs from its row, or a row that is already used, fails with `RowDivergence`.
The operations before the divergence stay applied, and the error fails the deploy in replay.
A job that does not finish keeps one of three [tickets](glossary.md#ticket) (`rspace++/src/rspace/space_store_handle.rs:136-151`):

- a parked ticket waits until the log positions below its first row are used
- a dormant ticket has no candidate row in the log
- a cut ticket ended its record before its last operation

`check_replay_data` reports each ticket that is left as `UnusedCommEvent` (`rspace++/src/rspace/replay_rspace.rs:487-505`).
Casper discards the leftover of a failed deploy, and for any other deploy the leftover fails the replay (`casper/src/rust/rholang/replay_runtime.rs:958-987`).
A parked job is a waker closure in the order state, not a task (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:1301-1335`).
So the evaluation never waits for a parked job, and a forged log cannot hang replay.

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): rigged replay reports parked, dormant and cut tickets as `UnusedCommEvent`. Before, the native backend never waited for a row, failed four cases closed, and ended with `Incomplete` or `Stalled`.*

**Rule NE-5: order.** A job commits only when each earlier log position on each channel of its lock-key set is used (rule R2, `rspace++/src/rspace/space_store_handle.rs:1092-1099`).
Otherwise CHECK-READY fails with `NotReady`, the transaction applies nothing, and the job parks its ticket (`rspace++/src/rspace/space_store_handle.rs:236-239`).
The commit that uses the last missing position wakes the job, which runs again from CHECK-READY (`rspace++/src/rspace/space_store_handle.rs:167-169`).
Every transaction of a space locks the config channel $`C(\mathit{sid})`$, so two transactions that conflict share a channel of their lock-key sets (rule R4).
So rigged replay commits the transactions of one space in the order of the rigged log.

*Changed by [decision 90](decision-register.md#decision-90): before, one conflict group ran the transactions of one space, in operation order, by the per-space key of [I-11](decision-register.md#i-11).*

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the predecessor rule on the channels of the lock-key set orders the transactions. Before, each row named `S(sid)` in its footprint, and the journal predecessor rule ordered the rows of one space ([decision 92](decision-register.md#decision-92)).*

## 9. System processes of the VectorDB family

Three system processes serve the VectorDB family ([decision 57](decision-register.md#decision-57)).
Only a build with the feature `chromadb` registers `embed` and `ann`, as the base registers its Chroma processes ([decision 113](decision-register.md#decision-113)).
The VectorDB space type and `rho:lang:vector` exist in every build.
Table 10 names them, and section [N16 of the design](design.md#n16-phase-p6-the-chromadb-search-backend) explains their code.

*Table 10. The system processes of the VectorDB family.*

| URN | Channel | Body reference | Call |
|---|---|---|---|
| `rho:lang:vector` | `[0xE0, 0x23]` | 235 | `vec!(ret, op, x…)` |
| `rho:vectordb:embed` | `[0xE0, 0x24]` | 236 | `embed!(ret, texts)` |
| `rho:vectordb:ann` | `[0xE0, 0x25]` | 237 | `ann!(ret, space, channel, query, options)` |

**Rule SP-1: calls and replies.** Each process takes the reply channel first, so `!?` applies ([decision 115](decision-register.md#decision-115)).
It replies `[true, value…]`, or a failure reply with a fixed text, so `try … catch` reads the reply.
`rho:lang:vector` replies `[false, code, detail]` with a code of rule SP-2.
`embed` and `ann` reply `[false, code, message]` in the failure form of `io::response::err` of `ca-canary` (`rholang/src/rust/interpreter/reified/system_processes.rs:511-522`).
The code is `EXT_BAD_ARG` or `EXT_FAILED` ([decision 105](decision-register.md#decision-105)).

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the failure replies of `embed` and `ann` take the reply form of `ca-canary`. Before, they had a base code of DR-114.*

A call with send params aborts the deploy with `ParamsUnsupported`, and a persistent call `!!` to `rho:lang:vector` aborts it with `PersistentOpCall`.
A persistent call to `embed` or `ann` also aborts with `PersistentOpCall` at the send, before any service call (`rholang/src/rust/interpreter/reified/system_channels.rs:143-158`).

*Changed by the base change to `ca-canary` ([decision 161](decision-register.md#decision-161)): rule A21 aborts a persistent call to `embed` or `ann` at the send. `ca-canary` has no rule P2 of DR-114. Before, the call failed at its fire with `SystemProcessShapeError`, by rule P2 ([decision 106](decision-register.md#decision-106)).*

**Rule SP-2: the operations of `rho:lang:vector`.** The call `vec!?(op, x…)` names one of five operations (`rholang/src/rust/interpreter/tensor/ops.rs:221-259`):

- `add(a, b)` and `scale(v, s)` reply a vector, and `dot(a, b)` replies a number.
- `norm(v)` and `distance(a, b)` reply the `f64` nearest to the root of an exact square, with ties to even.

`add`, `scale` and `dot` compute exactly, and they reply in the widest kind of their inputs ([decision 66](decision-register.md#decision-66)).
When every input is an integer or a Boolean, the reply is a `GInt`, or a `GBigInt` when the value does not fit.
When an input is a big rational or a fixed point and no input is a float, the reply is a `GBigRat`.
When an input is a float, the reply is a `GDouble`, the one rounding of the exact value.
So `dot` rounds its exact sum once, and never a partial sum ([decision 54](decision-register.md#decision-54), `vector_replies_exact`, S27 of `VectorOps.v`).
The reply of `norm` and `distance` is correctly rounded (`root_midpoint_nearest`, S28 of `VectorOps.v`).

The failure codes are `UnknownMethod`, `BadArgument`, `NotAVector`, `NotANumber`, `NonFiniteValue`, `MalformedNumber`, `DimensionMismatch` and `ValueOutOfRange`.
The process makes no host-work reservation (`rholang/src/rust/interpreter/reified/system_processes.rs:485-505`).
*Changed by [decision 89](decision-register.md#decision-89): before the merge of `4c58a925f`, the process reserved its work on the host-work budget of the deploy. A rejection failed the deploy. Its work now charges nothing.*

**Rule SP-3: `embed`.** The argument is one text, or a non-empty list of texts (`rholang/src/rust/interpreter/reified/system_processes.rs:552-572`).
A call holds at most 64 texts and at most 64 KiB of text.

Play asks the embedder of the node, and it replies `[true, vector, model]` for one text or `[true, [vector…], model]` for a list (`rholang/src/rust/interpreter/reified/system_processes.rs:574-601`).
Each vector is a list of `GFloat32` values.
A bad argument or a call over the quota gives `EXT_BAD_ARG` with the message `vectordb_embed: invalid argument`.
A failure of the embedder, a wrong number of vectors or a value that is not finite gives `EXT_FAILED` with the message `vectordb_embed: external service failed`.

**Rule SP-4: `ann`.** Play makes the checks of the call against consensus state, in this order (`rholang/src/rust/interpreter/reified/system_processes.rs:690-728`, [decision 104](decision-register.md#decision-104)):

1. `space` is a native VectorDB space with a mirror.
2. `query` is a text, or a numeric vector of the dimensions of the space whose elements are finite as `f32` values.
3. `options` is a map of the one key `k`, an `Int` in $`[1, \mathit{capacity}]`$.

A failed check gives `EXT_BAD_ARG` with the message `vectordb_ann: invalid argument` ([decision 105](decision-register.md#decision-105)).
A dangling space handle fails check 1, and any other failure of the config read fails the deploy, as for `getSpaceAgent`.
Replay makes none of these checks (rule SP-5).

After the checks, the embedder of the node embeds a text query, and the mirror of the node answers the nearest records of `channel` (`rholang/src/rust/interpreter/reified/system_processes.rs:775-812`).
The reply is `[true, ids, distances]`, with no watermark ([decision 114](decision-register.md#decision-114)).
It holds at most $`k`$ record ids as 32-byte byte arrays and their distances as `GFloat32` values.
A failure of the embedder or of the mirror gives `EXT_FAILED` with the message `vectordb_ann: external service failed`.

The ids are hints.
Only the query param `ids=` of a receive turns them into a decision, and the exact order of rule VD-4 decides ([decision 58](decision-register.md#decision-58)).

**Rule SP-5: recorded replies.** `embed` and `ann` are recorded processes, as the GPT-4 process of `ca-canary` is ([decision 104](decision-register.md#decision-104), [decision 116](decision-register.md#decision-116)).
Their body references are in `non_deterministic_ops()` (`rholang/src/rust/interpreter/system_processes.rs:615-672`).
Play records each reply as it is, a failure reply included, on the produce event of the call (`rholang/src/rust/interpreter/reduce.rs:846-851`).
A reply that the produce cannot deliver keeps its output, so the dispatcher records it (`rholang/src/rust/interpreter/reified/system_processes.rs:814-829`).

Replay makes no check of the call, and it asks no embedder and no mirror.
It produces the recorded output on the reply channel (`rholang/src/rust/interpreter/reified/system_processes.rs:541-545`, `637-641`).
So two nodes with other services compute the same state.
*Changed by decision 104: before, replay made the checks of rule SP-4 too ([decision 67](decision-register.md#decision-67)).*

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): play records each reply on the event of the call, and replay checks no record. Before, play recorded each reply on the produce event of the reply. It turned a success that was not plain data into `EXT_FAILED` and a success over the record room into `EXT_OUTPUT_TOO_LARGE`. Replay rejected an empty record or a record that was not plain data with `BugFoundError`.*

**Rule SP-6: the `config` reply of a mirrored space.** The reply of `space!?("config")` holds one more entry for a space with a mirror (`rholang/src/rust/interpreter/reified/handle.rs:702-731`).
The entry `"mirror"` is the map `{"backend": "chroma", "collection": c}`.
Here `c` is `rrs-` and the lowercase hex of the first 16 bytes of the space id.
The stored config record does not change, so the name of the collection is never consensus state.
The entry is a derived entry of the VectorDB discipline, and rule RG-4 states the rule for each discipline.

## 10. The ChromaDB mirror

A VectorDB space with the factory param `mirror = "chroma"` has a mirror on each node ([decision 58](decision-register.md#decision-58)).
The mirror is a copy of the records of the space in the ChromaDB database of the node.
It is a hint index for `ann`: it never decides a COMM, and nothing in consensus reads it.
The mirror follows the oracle mode of File I/O: only a play writes it, and nothing repairs it ([decision 114](decision-register.md#decision-114)).
Section [N16 of the design](design.md#n16-phase-p6-the-chromadb-search-backend) explains the code, and [`docs/rholang/chromadb.md`](../../rholang/chromadb.md) explains how to run a node with a mirror.
The net writes of a commit are the [commit effect](glossary.md#commit-effect) of the VectorDB discipline (rules CC-1 to CC-4).

**Rule MR-1: net writes.** After each commit of a transaction of a mirrored space, the node computes the net writes of the transaction (`rholang/src/rust/interpreter/spaces/mirror.rs:303-377`).
The first and the last event of each record id decide:

- A record that the transaction stores and keeps is an upsert, when the record has a vector whose elements are finite as `f32` values.
- A non-persistent record that the transaction removes is a delete.
- A record that the transaction stores and removes again, and a record that a peek removes and Rule E stores again, write nothing.

A delete names every removed record, also a record without a vector. The mirror never holds such a record, so the delete has no effect.
The computation has no meter, no error path and no wait, so it never changes the outcome, the events or the charges of a transaction.

**Rule MR-2: the batch of a commit.** The net writes of one commit make one batch, with the upserts and the deletes in record-id order (`rholang/src/rust/interpreter/spaces/mirror.rs:174-192`).
*Changed by [decision 98](decision-register.md#decision-98): before, the journal of an evaluation kept the last net write of each record id. The start of each root evaluation dropped a journal that no result settled.*

**Rule MR-3: publication.** In play, a commit publishes its batch before it releases its stripes, whatever the final result of the deploy (`rholang/src/rust/interpreter/reified/runtime.rs:248-267`, [decision 98](decision-register.md#decision-98)).
So two commits on one record id publish in commit order.
A failed deploy, an exploratory deploy and the play of a block that consensus does not keep publish their commits too.
Replay and reporting publish nothing, as no replay of the base calls a service.
A mirror write gives no reply to the program, so nothing is recorded.

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the rule names replay and reporting only. Before, it also named native replay, which published nothing.*

*Changed by decision 98: before, a final evaluation result with no errors published the journal, and every other result dropped it ([decision 66](decision-register.md#decision-66)). Native replay also published to the mirror of the node that replayed.*

**Rule MR-4: the writer.** One task of the node applies the batches in publication order, from a bounded queue of 1,024 batches (`rholang/src/rust/interpreter/reified/vectordb_services.rs:267-341`).
For each batch, it makes the collection, upserts the records and deletes the ids (`rholang/src/rust/interpreter/reified/vectordb_services.rs:239-250`).
A batch that fails is applied again from its start, with at most 3 attempts. The pauses between the attempts are 100 and 200 milliseconds.
A publication never waits: a batch that finds the queue full, or that fails after its attempts, is dropped ([decision 114](decision-register.md#decision-114)).

*Changed by decision 114: before, a batch also registered its channels, and a dropped batch marked its collection dirty for the reconciler.*

**Rule MR-5: no repair.** Nothing repairs the mirror ([decision 114](decision-register.md#decision-114)).
The writes of failed deploys, exploratory deploys and the plays of dropped blocks stay in the mirror.
So `ann` can reply an id that names no stored record.
The records of the deploys that other nodes play never reach the mirror of a node, so `ann` can miss a record.
Consensus never depends on these effects, because only the query param `ids=` turns a hint into a decision (rule SP-4).

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): the rule no longer quotes DR-114, because `ca-canary` has no DR-114. Before, the rule said that the base also undoes nothing external, and it quoted DR-114: "Nothing external is undone on rejection or orphaning".*

*Retired by decision 114: on each finalized block, the reconciler of the node repaired each dirty or stale collection to the finalized state. A finished repair set the watermark of the collection.*

**Rule MR-6: the limits of the mirror.** The mirror of a node holds the writes of the plays of that node, without the dropped batches.
The queue of the writer is in memory, so a restart loses the batches that the writer did not apply.
After an LFS bootstrap, the mirror holds no record of the imported state, because only the commits of a play write it.
`ann` reports no watermark, so its reply does not tell how current the mirror is.

*Changed by decision 114: before, the mirror reflected the finalized view of the registered channels, and `ann` reported the watermark of that view.*

**Rule MR-7: nodes without a mirror.** A build without the feature `chromadb` registers no `embed` and no `ann`, and its publications drop their batches ([decision 113](decision-register.md#decision-113)).
In a `chromadb` build, a node without a ChromaDB endpoint has no writer, so its publications drop their batches (`rholang/src/rust/interpreter/reified/vectordb_services.rs:441-462`).
Then `ann` replies `EXT_FAILED` in play for a call that passes its checks.
An observer installs the unavailable services, so it has no embedder, no mirror and no writer ([decision 109](decision-register.md#decision-109), `node/src/rust/runtime/setup.rs:985`, `rholang/src/rust/interpreter/reified/vectordb_services.rs:464-473`).
Each node with a validator key has its own database (`CHROMA_DATABASE`), so a node never writes the mirror of another node ([decision 61](decision-register.md#decision-61)).

*Changed by decision 114: before, a node with a writer also started the reconciler.*

*Changed by the base change to `ca-canary` ([decision 162](decision-register.md#decision-162)): `docker/shard.yml` passes no Chroma environment to its nodes. So the operator gives each node with a validator key the endpoint and its own database.*

## 11. Determinism

Every node must compute the same result for a deploy, and the replay of a block must compute that result again.
The rules of the earlier sections make each space operation deterministic.
This section collects them in eight rules, and it gives a replay trace and a merge trace with their recorded roots.

**Rule DT-1: canonical order.** Every choice among the entries that an operation sees in a collection uses one of these orders:

- A head-only collection orders its entries by the pair of the order and the bincode bytes (rules QD-1, SK-1 and PQ-4).
- A bag, a set and the ties of a VectorDB collection use the pick order of the operation ([decision 102](decision-register.md#decision-102)). Play picks at random, and replay follows the recorded row (rules BG-1, ST-3 and VD-4).
- A PathMap receive visits the paths in path-key order, with the exact path first (rule PS-5).
- A join searches the positions of its canonical group in order, and it never goes back (rules JN-3 and JN-8).

The order of DR-75 sorts by the hash of the source produce or consume of each entry, and then by its digest.
No such choice depends on the order of a list in memory, on the order of a hash map, or on the timing of threads.
Racing play decides which entries an operation sees, and the event log of play records that interleaving (rule DT-5).
Replay makes each choice of play again ([decision 124](decision-register.md#decision-124)).

*Changed by [decision 124](decision-register.md#decision-124): before, the rule applied to all the entries of a collection, and no choice depended on the timing of threads. Under racing play, the timing decides which entries an operation sees.*

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the event log of play records the interleaving. Before, the journal recorded it.*

**Rule DT-2: orders and ids.** An order comes from a counter that the transaction consumes and produces again (rules OC-1 to OC-3).
An index name comes from the allocator of an Array or a Vector space (rules AL-1 to AL-4).
A re-issued persistent operation keeps the order of its first round (rule QD-9).
A space id and a random-tail name come from the random state of their call (rules SM-1 and HM-4).
So no order and no id depends on time, on the node, or on a cache.

**Rule DT-3: operation order.** Racing play runs the transactions of one space in arrival order, because each of them locks the config channel $`C(\mathit{sid})`$ (`rholang/src/rust/interpreter/spaces/generic.rs:9-11`).
A transaction logs its events in its commit, and the commit releases the lock stripes of the transaction at its end (`rspace++/src/rspace/rspace/space_play.rs:3-19`, `rspace++/src/rspace/space_store_handle.rs:1130-1131`).
So two transactions that share a channel appear in the event log of play in commit order ([decision 156](decision-register.md#decision-156)).
Rigged replay commits a transaction only when the earlier log positions on its lock keys are used (rule NE-5).
So play and rigged replay stage the same operations in the same order.

*Changed by [decision 93](decision-register.md#decision-93): before, the scheduler ran the transactions of one space in one conflict group, in operation order (rule NE-5). Each staged operation ran under its own sub-order ([decision 19](decision-register.md#decision-19), item D3).*

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the event log of play holds the commit order, and rigged replay follows it. Before, each row named `S(sid)` in its footprint, and the predecessor rule of the journal ordered replay.*

**Rule DT-4: costs.** The phlo of a space operation comes only from the host charges of its rows (rule SM-8a).
The cost schedule, the COMM ledger and the holds of `ca-canary` apply as for the equivalent host program.
A view load charges nothing, so a cache hit and a cache miss cost the same (rule NE-2).
So the cost of a deploy is a function of the deploy, its pre-state and its event log.
Rigged replay of the event log reproduces that cost (rule NE-3).

The id of a data channel or a collection counter holds the key of rule HM-1.
A field of the new syntax adds bytes to the key only when it is present ([decision 155](decision-register.md#decision-155)).
So a channel without the new syntax has the bytes that `ca-canary` gives it.
The channel bytes of a produce or a consume pay for the id at the byte rate.

*Changed by [decision 89](decision-register.md#decision-89): before the merge of `4c58a925f`, a job reserved host work before each read and each copy ([decision 40](decision-register.md#decision-40) and [decision 42](decision-register.md#decision-42)). A view load charged its key and its value.*

*Changed by [decision 124](decision-register.md#decision-124): before, the cost of a deploy was a function of the deploy and its pre-state. Under racing play, the cost can depend on the interleaving, which the journal records.*

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the phlo comes from the host charges of the rows. Before, it came only from the observer calls of the staged produces, consumes and COMMs.*

*Changed by the base change to `ca-canary` ([decision 155](decision-register.md#decision-155)): a field of the new syntax adds bytes only when it is present. Before, each `Par` of the channel added 8 bytes to the id ([decision 112](decision-register.md#decision-112)).*

**Rule DT-5: roots.** The event log of play records the interleaving of the deploy ([decision 156](decision-register.md#decision-156)).
The post-state root of a deploy is a function of its pre-state root, its term, its random state, its phlo limit and its event log.
Rigged replay of the deploy from its pre-state reaches the errors, the phlo and the root of play (rule NE-3).

Each run of a sequence of deploys certifies every deploy ([decision 93](decision-register.md#decision-93) and [decision 111](decision-register.md#decision-111)).
Each deploy reaches an outcome that its program allows (test `n9_run_twice_assert_canonical_equal`).

*Changed by [decision 93](decision-register.md#decision-93) and [decision 89](decision-register.md#decision-89): before, the root was a function of the pre-state root, term, random state and limits alone. The limits included the host-work limits. Two fresh runtimes gave the same canonical run of one sequence of deploys.*

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the event log of play records the interleaving, and rigged replay reaches the result of play. Before, the journal recorded it. Native replay reproduced the errors, the journal, the phlo, the authority events, the byte observations and the root of play.*

**Rule DT-6: event coverage.** The event log of a deploy covers every change of the deploy to the state.
The merge of the index of the log over the pre-state gives the post-state:

```math
\mathrm{merged}\bigl(\mathit{pre},\ [(\mathit{post},\ \mathrm{index}(\mathit{log}))]\bigr) = \mathit{post}
```

So the merger sees every space write, and two branches that use one ordered collection race on its counter (rule OC-5).
The theorem `coverage_commit` (`EventCorrelation.v:8131`) proves the rule for one transaction.
The test `space_event_coverage_debug_assert` checks every family, and `space_event_coverage_names_dropped_channels` shows that a log without its counter or token events fails.

**Rule DT-7: rehydration.** After a restart, the first operation on a space reads the space from the trie (rule QF-2).
A view load charges nothing, so a warm cache and a cold cache cost the same (rule NE-2).
So for one event log, a restarted node pays what a node without a restart pays, and both reach the same root.

*Changed by [decision 89](decision-register.md#decision-89): before the merge of `4c58a925f`, a view load charged its key and its value before it decoded the value.*

*Changed by [decision 124](decision-register.md#decision-124): before, the last sentence held for any two plays. Racing play can give two plays other journals, so the rule now holds for one journal.*

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the rule holds for one event log. Before, it held for one journal.*

**Rule DT-8: execution context.** User deploys run in the play and in the rigged replay of `ca-canary` ([decision 156](decision-register.md#decision-156)).
Each space error maps to an error class of `ca-canary`, so play and replay fail with the same code (rule NE-1).
The sweep of temp and seq spaces runs at one point of each root evaluation, in play, in replay and in reporting (rule QF-8).

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): user deploys run in play and rigged replay, and space errors take the classes of `ca-canary`. Before, they ran in native execution, protocol version 6 ([decision 69](decision-register.md#decision-69)), and a space error was a `ReduceError`.*

### 11.1 The replay trace

The replay trace runs the example `queue-fifo` on the test chain of `rholang/tests/support/certify.rs`.
Table 12 gives its inputs, and the program is the text of `examples/reified_rspaces/queue_fifo.rho`:

```rholang
// A queue space gives back its records in the order in which they arrived:
// first in, first out.
//
// Each send waits for the reply of the handle method produce, so the arrival
// order is "A", "B", "C". The three receives take the records in that order.
// The result leaves the space on the name `out`, which this deploy creates
// outside the use block, so it routes to the default space.
new factory(`rho:space:hashmap:queue`), out in {
  for (queue <- factory!?("default")) {
    queue!?("produce", "jobs", ["A"]);
    queue!?("produce", "jobs", ["B"]);
    queue!?("produce", "jobs", ["C"]);
    use queue {
      for (@first <- @"jobs") {
        for (@second <- @"jobs") {
          for (@third <- @"jobs") {
            out!([first, second, third])
          }
        }
      }
    }
  } |
  for (@taken <- out) { @"rrs.example.queue"!(taken) }
}
```

*Table 12. The inputs of the replay trace.*

| Input | Value |
|---|---|
| Pre-state | The empty state of a new runtime over an in-memory store, with the system processes installed |
| Random state | `Blake2b512Random` of the bytes of the label `queue-fifo queue_fifo.rho` |
| Phlo limit | 100,000,000 |

*Changed by [decision 89](decision-register.md#decision-89): the table had the row "Host-work limits", with the value `offered_funded_v6_host_work_limits`, the limits of protocol version 6. A deploy now has no host-work limits.*

*Changed by the base change to `ca-canary`: the trace runs on the test chain of `rholang/tests/support/certify.rs`, which sets no deploy signature. Before, the trace ran on the native test chain of `rholang/tests/support/native.rs`, with the deploy signature `rrs-native-spaces` and the phlo limit 1,000,000.*

*Table 13. The result of the replay trace.*

| Step | Result |
|---|---|
| Play | The deploy reports `["A", "B", "C"]` on `@"rrs.example.queue"` and uses the phlo 13,766. |
| Rigged replay | The replay reproduces the error codes, the cost and the root of play, and it uses each COMM event of the log. |
| Post-state root | `b6596ca8c61e457fe77c11e1d2150b97b8adec1942f70639203c64cb71d68cb6` |

*Changed by [decision 90](decision-register.md#decision-90) (step E): the merge with `feature/cost-accounted-rho` at `702496775` changes the phlo and the root of the trace. Before, the deploy used the phlo 55,973 and reached `36cf8734055ee8a51bccea4ceeb5f29133f6767f04bafb6dc6aedea3abfcd8c9`.*

*Changed by [decision 112](decision-register.md#decision-112): the syntax moved to protobuf fields. Before, the deploy used the phlo 56,119, and the root was `3d19dc5ffc29041be3c383fa8459f157bc8bd11990d1ececddcf4d26630a9414`.*

*Changed by the base change to `ca-canary`: the deploy plays on the store and the cost model of `ca-canary`, and rigged replay certifies it. In three runs, the build reaches this root on the racing runtimes with 0, 2 and 8 workers. Two of the runs report the phlo on each runtime, and it is 13,766 each time. Before, native replay certified the deploy, the deploy used the phlo 48,615, and the root was `22da5dffb8ee4fe7c82e0b8edf9dd26538301ef968afd04418989c2f63c6925c`.*

The test `determinism_replay_trace_root_is_pinned` (`rholang/tests/reified_examples_execute.rs`) runs the trace on each racing runtime and pins the root ([decision 111](decision-register.md#decision-111)).

### 11.2 The merge trace

The merge trace uses the rig of `rholang/tests/reified_cross_block_merge.rs`, which builds the merge index of each branch as Casper builds it for a block.
Block 1 runs this program with the label `rrs-spec-merge-setup-0` on the chain of section 11.1, and the chain checkpoints the root R1:

```text
new factory(`rho:space:hashmap:bag`) in {
  for (space <- factory!?("default")) {
    for (a <- space!?("gensym")) {
      for (b <- space!?("gensym")) {
        for (c <- space!?("gensym")) {
          for (d <- space!?("gensym")) {
            @"rrs-p9-handle-0"!(*space) | @"rrs-p9-names-0"!(*a, *b, *c, *d)
          }
        }
      }
    }
  }
}
```

Two branches then run one deploy each from R1, as two sibling blocks do.
Each branch takes the handle and the names of block 1 with peeks, and it stores one record on the name `d`.
The left branch runs this program with the label `rrs-spec-merge-left`:

```text
for (space <<- @"rrs-p9-handle-0") { for (a, b, c, d <<- @"rrs-p9-names-0") {
d!(1)
} }
```

The right branch runs the same program with `d!(2)` and the label `rrs-spec-merge-right`.
A bag has no counter, so the logs of the branches do not race, and the merge applies both records (rule BG-7).

*Table 14. The roots of the merge trace.*

| State | Root |
|---|---|
| R1, after block 1 | `9c3a8a13ab61af2fd9b2c3daf29a9361862e85a474d5f02be2c179476b96f483` |
| The left branch | `05ad492b1382fbd25a15a4d6bd07ed6405128eba80dc2f071afc922bdfb71063` |
| The right branch | `1a9a87e5a2b29166ad1a123f28e498854b3ee7a3b66840382839f747dc027e83` |
| The merge of both branches | `16568b7d3e60a3d5d4deb18ce5d22a86b1ab00d93c5faeb65a0861906a9a71b0` |

*Changed by [decision 90](decision-register.md#decision-90) (step E): the merge with `feature/cost-accounted-rho` at `702496775` changes the four roots. Before, they were `98c68b5e2deb454a81cded3fec6dfa349081beb6f7f234b2501ec0a97795165f`, `d7cabfa35f3dd880fdcf8705d1c5d3656940c3f96f3e85db472845bda9ec7b12`, `dc94fd62a404c3e956dc4da1afafecedc95289808b1beee2b09d1cc94744a2fa` and `8825f3dd7faa2838e09f01cc305babe2d3580d7c9798944c22673d2189e69bf3`.*

*Changed by [decision 112](decision-register.md#decision-112): the syntax moved to protobuf fields, and the four roots changed. Before, they were `742247a16a086ed95fc4187af2f6cbb17d61a3980323bffe398e014b884cd155`, `ff5d2983ce9ac378091f999755aee6fc24717c765768e38a8fafa01202e05cc4`, `53e3286a371559a5cf0661bbf3d444a1f19fff2f6a1c8d42bc328b5dbfec15a2` and `a9109d463d831f2f0e12f66e2b1e03af4e64533130a7cc8faa891901174a4203`.*

*Changed by the base change to `ca-canary`: the deploys run on the store and the cost model of `ca-canary`, and the four roots changed. The build reaches these roots in three of three runs. Before, they were `23f3bef617558e0271677109023fc2eb3d9b8f16cc4270459ab9e88d095d2300`, `3b2074213e0ee26f24c049990ebd9c5401e7291029eeb4f464b6356a043bcc01`, `4b0df8853f40f33b839884bcaed13ce209f78452d32b2380cf2ddd04ddf24c1d` and `c74fc252fbb9692596c7cd0bd9667971b6eca981dccbd31eb02d82f5bd1c5413`.*

The merged root is also the root of both serial orders of the two deploys.
The test `space_determinism_merge_trace_roots_are_pinned` (`rholang/tests/reified_cross_block_merge.rs`) runs the trace and pins the four roots.
A change of a root changes one of these traces, so the specification must then record the new root.

## 12. Space kinds

A [space kind](glossary.md#space-kind) adds space families, system processes and external services to the node ([decision 127](decision-register.md#decision-127)).
A seam is a trait item or a row of the registry where a kind gives its own behavior ([register](decision-register.md#terms-used-in-this-register)).
Behavior that varies by space kind goes through a seam, and new code in a shared layer names no space kind ([decision 126](decision-register.md#decision-126)).
This section states what the shared code requires of a kind, and what the shared code guarantees to a kind.

The [kind author guide](kind-author-guide.md) gives the procedure for a new kind, with two worked examples.
Section [N21 of the design](design.md#n21-the-seams-of-a-space-kind) explains the code of the seams.
The kind seams plan [[KSPLAN](decision-register.md#ref-ksplan)] is the source of the rules KR-1 to KR-9 of section [12.6](#126-the-rules-for-a-space-kind).
Table 15 lists the seams of this section with their rules.

*Table 15. The seams of a space kind and their rules.*

| Seam | What a kind gives | Rules |
|---|---|---|
| The registry of space kinds | One value of the type `SpaceKind`: the families, the system processes and the installer of the services of the kind | RG-1 to RG-4, and FA-1 to FA-3 |
| The constructor of a family | The [constructor schema](glossary.md#constructor-schema), the [param rules](glossary.md#param-rule) and the [creation rule](glossary.md#creation-rule) | FA-4 and FA-6 |
| The [query window](glossary.md#query-window) | Four types and the steps of the trait `QueryWindow` | QW-1 to QW-6 |
| The [engine route](glossary.md#engine-route) | The constant `Discipline::ENGINE_ROUTE` | ER-1 and ER-2 |
| The [commit capture](glossary.md#commit-capture) | A capture and its [commit effect](glossary.md#commit-effect) | CC-1 to CC-4 |
| The [kind handler](glossary.md#kind-handler) | The handler of a system process, in one of two forms | KH-1 to KH-3 |

A kind also implements the trait `OuterStore`, the trait `Discipline`, or both.
Sections [2](#2-outer-stores) and [3](#3-inner-collections) state the rules of the built-in stores and collections.
The [kind author guide, section 3](kind-author-guide.md#3-architecture-the-seams-of-a-kind) lists the items of the two traits.

### 12.1 The registry of space kinds

The registry of space kinds holds the 32 built-in families, and then the families of each registered kind (rule FA-1).
A kind registers itself with one static value of the type `SpaceKind` (`rholang/src/rust/interpreter/spaces/families.rs:641-650`).
The value holds the families of the kind, its [system processes](glossary.md#system-process) and the installer of its external services.
The registry reads no setting of the node, so one binary of the node gives one set of kinds.
The node calls the installer of each kind once at its start, and it tells the installer whether the node is a validator (`rholang/src/rust/interpreter/spaces/families.rs:674-678`).

**Rule RG-1: the registry check.** The node checks the registry once at its start, before it opens a store (`node/src/rust/runtime/setup.rs:350-352`).
A registry with a fault stops the start, and the error names each broken entry.
So the registration of a kind must have none of these six faults (`rholang/src/rust/interpreter/spaces/families.rs:706-797`):

1. The factory channel of a family has another URN than the family.
2. A channel of a kind takes an op byte outside the ranges of rule RG-2.
3. Two channels of the kinds share one op byte.
4. Two system channels have one URN. An alias of a kind family counts as a URN.
5. An alias of a kind family does not start with `rho:space:`.
6. A key of a constructor schema has no [param rule](glossary.md#param-rule).

The check looks for the faults 1 and 6 in the built-in families too.
So each URN names one channel, and each op byte of a kind selects one factory or one process.

**Rule RG-2: op bytes.** A factory channel or a process channel of a kind must take its op byte from one of three ranges (`rholang/src/rust/interpreter/reified/system_channels.rs:132-134`).
The ranges are `0x26` to `0x2F`, `0x33` to `0xCF` and `0xE0` to `0xFE`.
The other op bytes belong to the built-in channels, to the markers and to the agent tag.
A channel with the op byte $`b`$ has the id `[0xE0, b]` and the body reference $`200 + b`$ (`rholang/src/rust/interpreter/reified/system_channels.rs:35`).

**Rule RG-3: the factory channel of a kind family.** The factory of a family of a kind must have the URN `rho:space:<outer>:<inner>` (rule RG-1, fault 1).
Here `<outer>` is the name of the outer store of the family, and `<inner>` is the name of its discipline.
The function `Family::channel` derives this URN at compile time, and it gives the channel the arity 2 for `(ret, ctor)` (`rholang/src/rust/interpreter/spaces/families.rs:478-484`).
A URN of more than 64 bytes stops the build of a kind that uses the function (`rholang/src/rust/interpreter/spaces/families.rs:592`).
The config record of each space of the family holds the two names, and the dispatch finds the family by them (rule FA-2).

**Rule RG-4: derived config entries.** A discipline can give derived entries for the reply of `space!?("config")` (`rholang/src/rust/interpreter/spaces/generic.rs:775-777`).
The reply then holds each entry of the stored config record and each derived entry (`rholang/src/rust/interpreter/reified/handle.rs:702-731`).
The stored [config record](glossary.md#config-record) does not change, so a derived entry adds nothing to the state.
A derived entry must be a function of the space id and of the config record, because replay computes the reply again.
The default gives no entry, and a config that names no registered family has no derived entry.

### 12.2 The query window

A discipline whose receives select records by a query has the [query window](glossary.md#query-window) ([decision 138](decision-register.md#decision-138)).
The [join engine](glossary.md#join-engine) asks such a discipline which records a query makes eligible, and in which order.
The discipline answers through the steps of the trait `QueryWindow`.
VectorDB is the one built-in discipline with this window, and section [3.9](#39-vectordb) states its rules.

**Rule QW-1: the window of a discipline.** Each discipline names one of five windows: `Head`, `Lanes`, `Scan`, `Classes` or `Query` (`rholang/src/rust/interpreter/spaces/generic.rs:503-521`).
The set of the windows is closed, so a kind selects a window and cannot add one.
A PathMap space has no query window.
The join source of the PathMap store refuses a discipline with the window `Query` (`rholang/src/rust/interpreter/spaces/pathmap/join.rs:727-729`).
So an operation of such a family that passes its checks fails with `Inconsistent`.

**Rule QW-2: the steps.** A discipline with the window `Query` must give four types and the steps of the trait `QueryWindow` (`rholang/src/rust/interpreter/spaces/disciplines/query.rs:128-268`).
The types are the config of a space, the key of a record, a checked query and the rank of an eligible record.
The trait has 14 steps, and a kind must write the 12 steps that have no default body.
The join engine holds the values of the four types, and it reads no field of them.
It calls the step `config` at the start of each operation, and once more for the record of a send (`rholang/src/rust/interpreter/spaces/join.rs:2457-2460`, `2725-2728`).

Each step must be a deterministic function of its arguments, and the staged view is one of these arguments (rules KR-1 and KR-2).
A step draws a random pick only through the order `EligibleOrder::Pick`, which the engine gives to the step `eligible` (`rholang/src/rust/interpreter/spaces/disciplines/query.rs:91-99`).
A kind keeps the plain [record envelope](glossary.md#record-envelope), so a query kind computes the key of a record from its payload.
The engine reads the order, the payload and the key of a stored record only through the steps `record_ord`, `payload` and `record_key`.

The step `policy_of_query` has a default body, which keeps the named params and the first positional value of a query.
A kind with this default must refuse a query with more than one positional value in `Discipline::check_values`.
The step `list_offer` has a default body too, which rule QW-5 states.
A discipline without the window sets the type `NoQueryWindow`, whose steps fail closed (`rholang/src/rust/interpreter/spaces/disciplines/query.rs:273-370`).
A discipline that names the window `Query` and sets `NoQueryWindow` builds, and each operation that the join engine runs for it fails with `Inconsistent`.

**Rule QW-3: the value check of a query.** The step `policy_query` turns the policy of a waiter into a checked query, and it is the value check of a query ([decision 148](decision-register.md#decision-148)).
The join engine calls the step for the query of each bind before a waiter parks (`rholang/src/rust/interpreter/spaces/join.rs:2848-2859`, `4107-4109`).
So a value that the step refuses fails the operation before any staging of its waiter.
A parked waiter then holds only a query that the step accepts, and no later send on its collections fails for a refused value.

**Rule QW-4: single mode.** A bind in single mode binds one record.
The step `eligible` gives the eligible records of its query in selection order, each with its rank.
The engine searches these records in that order for a record whose data the pattern binds.
The step `single_data` gives the data of a record, and the step `flight_eligibility` answers for the element in flight of a send.
A bind without a query sees each stored record, in the order of the window `Scan`.

**Rule QW-5: list mode.** The steps `is_list_query` and `mode` decide whether a query is in [list mode](glossary.md#list-mode).
A bind in list mode stands alone, so a join with such a bind fails with `ListModeInJoin` before any staging (`rholang/src/rust/interpreter/spaces/join.rs:354-404`).
A list-mode bind binds one value, which is the list of the values of its members in delivery order.
The step `list_selection` gives the members of the list and the values that the pattern binds.
The step gets no pick order, so the list must be a deterministic function of the view and of the query.

A kind builds the data of a list with the shared function `list_data`, so each kind builds a list in the same way (`rholang/src/rust/interpreter/spaces/disciplines/query.rs:474-501`).
A list of one member keeps the random state of that member, and a longer list merges the random states in delivery order.
The data of a list carries no [seal](glossary.md#seal).
The step `list_offer` gives the list that the element in flight of a send completes for a parked list waiter.
Its default body is the list of `list_selection` with that element, kept only when the element is a member.
A kind that writes this step itself must give the same list.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the data of a list carries no seal. Before, it had no cost authority and no cost stack.*

**Rule QW-6: the members of a list fire.** Two shared parts test and retire the members of a fire in list mode.
`StoreView::admits_records` runs the guard of the waiter over the values of the list, and then the theory of the space on each stored member (`rholang/src/rust/interpreter/spaces/generic.rs:206-216`).
`retire_list_members` retires the stored members that are not persistent (`rholang/src/rust/interpreter/spaces/disciplines/query.rs:372-417`).
Neither part is a step of the trait, so a kind cannot replace them.

The fire binds the element in flight of a send, or else the first member of the list.
When the list waiter does not peek, each other non-persistent stored member leaves through a `K_retire` COMM in the same transaction.
A persistent member stays in its collection.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): `admits_records` and `retire_list_members` test and retire the members. Before, four shared functions tested and retired them: `list_pairs`, `members_admit`, `member_failures` and `retire_list_members`.*

### 12.3 The engine route

**Rule ER-1: the route.** A discipline with `ENGINE_ROUTE = true` has the [engine route](glossary.md#engine-route) ([decision 142](decision-register.md#decision-142)).
The [join engine](glossary.md#join-engine) then runs each send, each receive, each join and each settle job of the discipline (`rholang/src/rust/interpreter/spaces/join.rs:323-346`).
Such a discipline writes the steps of its window, and it writes no plan of its own.

The default of the constant is false, and no built-in discipline sets it (`rholang/src/rust/interpreter/spaces/generic.rs:605`).
Without the engine route, an operation on the `Single` route runs in the driver of its discipline.
An operation on the `Join` route runs in the join engine (section [3.8](#38-joins)).

**Rule ER-2: one route in play and in replay.** The route of an operation is a function of the discipline, the operation and the join groups of its data channel.
The route does not depend on the mode of the store, so play and rigged replay take the same route (`rholang/src/rust/interpreter/spaces/join.rs:323-346`).
The PathMap store sends each operation of its families to the join engine, with the constant or without it (`rholang/src/rust/interpreter/spaces/pathmap/join.rs:108-115`).

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the rule names play and rigged replay. Before, it named play and native replay.*

### 12.4 The commit capture and the commit effect

A [commit capture](glossary.md#commit-capture) lets a kind derive a value from each commit of its spaces ([decision 138](decision-register.md#decision-138)).
The value is the [commit effect](glossary.md#commit-effect), for example the writes that feed a search index outside the node.
The [mirror](glossary.md#mirror) of the VectorDB family is the one built-in capture (section [10](#10-the-chromadb-mirror)).

**Rule CC-1: the calls of a capture.** The function `Discipline::commit_capture` gives the capture of a space, or none (`rholang/src/rust/interpreter/spaces/generic.rs:756`).
The shared code asks for one new capture for each plan, and the default gives none.
It tells the capture each store of a record that the plan stages, the datum of a fire included.
It tells the capture each restart of the plan, and the capture must then forget its stores.
After the commit, it asks the capture one time for the effect, with the receipt of the transaction (`rholang/src/rust/interpreter/spaces/agent.rs:443-456`).

**Rule CC-2: no influence on the transaction.** No function of a capture and no function of an effect returns an error (`rholang/src/rust/interpreter/spaces/agent.rs:443-470`).
So a capture cannot change the outcome, the events or the charges of its transaction.
An effect is a derived value outside consensus, and two nodes can hold different derived values.

**Rule CC-3: publication.** In [play](glossary.md#play), the runtime publishes the effect of a commit one time (`rholang/src/rust/interpreter/reified/runtime.rs:257-261`).
It publishes after the commit and before the transaction releases its [lock stripes](glossary.md#lock-stripe).
So the effects of one space leave in commit order.
[Rigged replay](glossary.md#rigged-replay) and reporting derive the effect of each commit again, and the runtime never publishes it (`rholang/src/rust/interpreter/spaces/generic.rs:3556-3558`).

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): rigged replay and reporting derive the effect and never publish it. Before, the rule named native replay.*

A publication runs under these lock stripes, so an operation that needs one of them waits until the publication returns.
For this reason, the publication of the mirror never waits (rule MR-4).

**Rule CC-4: a derived value is not state.** An effect is not a part of the state of a space, and no state root covers it.
So a plan must read no value that a capture or an effect wrote (rule KR-1).
A program must read a derived index only through a [recorded process](glossary.md#recorded-process) (rules KR-5 and KH-3).
The index can propose records, and a plan must decide only over the stored records of its space.

### 12.5 The system processes of a kind

A kind can bring [system processes](glossary.md#system-process), each with a channel and a [kind handler](glossary.md#kind-handler) ([decision 145](decision-register.md#decision-145)).
The kind writes only the body of a process.
The form of the handler tells whether the process is a [recorded process](glossary.md#recorded-process) (`rholang/src/rust/interpreter/reified/system_processes.rs:253-260`).

**Rule KH-1: the call.** The channel of a kind process has a URN, an op byte of rule RG-2 and an arity.
The arity counts the reply channel, which is the first argument of each call, so the arity must be at least 1.
The pattern of the process has exactly this arity (`rholang/src/rust/interpreter/reified/system_processes.rs:392-401`).
So a call with another argument count never reaches the process, and its datum stays on the op channel ([agent API, section 2](agent-api.md#2-system-processes)).

The shared code reads the call and gives the handler the arguments after the reply channel.
It then produces the reply of the handler on the reply channel (`rholang/src/rust/interpreter/reified/system_processes.rs:848-864`).
It also checks the argument count before the handler runs, and a count that is not the arity fails with `IllegalArgumentError` (`rholang/src/rust/interpreter/reified/system_processes.rs:834-843`).
The pattern accepts only the arity, so no call of a program reaches this failure.

**Rule KH-2: a plain process.** A process with the handler form `KindHandler::Plain` runs its handler in play and in replay.
So a plain handler must be deterministic, because replay must compute the reply of play.
An error of the handler fails the call.
A persistent send to a plain process aborts the deploy with `PersistentOpCall` (`rholang/src/rust/interpreter/reified/system_channels.rs:143-158`).

**Rule KH-3: a recorded process.** A process with the handler form `KindHandler::Recorded` is a recorded process (`rholang/src/rust/interpreter/reified/system_processes.rs:871-901`).
Play calls the service of the process, and it records the reply, a failure reply included.
Replay delivers the record, and it never calls the service.
So a service can be non-deterministic, and two nodes with other services compute the same state.

The service gets no `CostManager`, the phlo meter of `ca-canary`, as an argument (`rholang/src/rust/interpreter/reified/system_processes.rs:271-279`).
A service must charge no [phlo](glossary.md#phlo), because replay never calls it and so cannot charge the same phlo.

The shared code builds each reply with the reply helpers of the base, and the URN of the channel is the process name.
Play records the reply of the service as it is (`rholang/src/rust/interpreter/reduce.rs:846-851`).
The failure `ServiceFailure::BadArgument` gives `EXT_BAD_ARG` with the message `<urn>: invalid argument`.
The failure `ServiceFailure::Failed` gives `EXT_FAILED` with the message `<urn>: external service failed`.
So a failure reply never carries the text of a provider.

Replay produces the recorded output on the reply channel (`rholang/src/rust/interpreter/reified/system_processes.rs:885-889`).
The body reference of each recorded kind process is in `non_deterministic_ops()` (`rholang/src/rust/interpreter/system_processes.rs:666-670`).
A persistent send to a recorded process aborts the deploy with `PersistentOpCall` at the send, as a persistent send to a plain process does (`rholang/src/rust/interpreter/reified/system_channels.rs:143-158`).

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): play records the reply as it is, and replay produces the record. Before, play turned a reply that was not plain data into `EXT_FAILED`, and a reply over the record room into `EXT_OUTPUT_TOO_LARGE`. Replay rejected an empty record or a record that was not plain data with `BugFoundError`. The service got no `RuntimeBudget`.*

*Changed by the base change to `ca-canary` ([decision 161](decision-register.md#decision-161)): rule A21 aborts a persistent send to a recorded process at the send. `ca-canary` has no rule P2 of DR-114. Before, the send failed at its fire with `SystemProcessShapeError`, by rule P2.*

### 12.6 The rules for a space kind

A kind is consensus code, because each validator computes the plans of the kind again in replay.
The host is the RSpace of the node, as the glossary entry [host operation](glossary.md#host-operation) defines it.
Each kind must obey the nine rules KR-1 to KR-9.
Each rule below is the normative text, and its heading in the kind author guide gives the reason and the tests.
No test can show that a kind obeys rule KR-1, KR-2 or KR-5 in each case, so a review protects them.

<a id="rule-kr-1"></a>**Rule KR-1: keep all state in host records.** A kind must keep all state of a space in host records on the [storage channels](glossary.md#storage-channel) of the space ([kind author guide, KR-1](kind-author-guide.md#kr-1-keep-all-state-in-host-records)).
No state root covers a value in a static, in a file or in a service, so a plan must read no such value.
A derived index is not state of a space when no plan reads it (rule CC-4).

<a id="rule-kr-2"></a>**Rule KR-2: make each plan a deterministic function.** A plan must be a deterministic function of the [staged view](glossary.md#staged-view), the operation and the picks of the host ([kind author guide, KR-2](kind-author-guide.md#kr-2-make-each-plan-a-deterministic-function)).
A kind must draw a random pick only through the pick helpers of the host.
These helpers are `Cx::pick_data_order` and the order `EligibleOrder::Pick` of the query window (rule QW-2).

<a id="rule-kr-3"></a>**Rule KR-3: lock every channel that a plan reads or writes.** A transaction must hold the lock of each channel that its plan reads or writes ([kind author guide, KR-3](kind-author-guide.md#kr-3-lock-every-channel-that-a-plan-reads-or-writes)).
The lock keys are the keys of phase A and the keys of the scope of phase B ([decision 94](decision-register.md#decision-94)).
The shared code computes the lock keys, so a kind writes no lock code.
The host refuses a staged operation on a channel outside the lock keys with `UnlockedChannel` (`rspace++/src/rspace/space_store_handle.rs:1308-1313`).

<a id="rule-kr-4"></a>**Rule KR-4: meter as a host operation and bound the work.** A space operation must meter each of its rows as a host operation of `ca-canary` ([kind author guide, KR-4](kind-author-guide.md#kr-4-meter-through-the-accounting-observer-and-bound-the-work)).
The host makes the charges of rule SM-8a, and no trait of a kind has a cost item (rule DT-4).
A kind must bound the work of one transaction, because the host charges price the rows of a plan and not its other steps.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): a space operation meters each row as a host operation. Before, the rule was "meter through the accounting observer and bound the work". A space operation metered only its COMMs and its stored bytes, through the calls of the accounting observer of the host.*

<a id="rule-kr-5"></a>**Rule KR-5: record the answer of a non-deterministic service.** A non-deterministic service of a kind must answer only through a [recorded process](glossary.md#recorded-process) ([kind author guide, KR-5](kind-author-guide.md#kr-5-record-the-answer-of-a-non-deterministic-service)).
Such a service must never decide a COMM, and a plan must call no service.
Rule KH-3 states the contract of a recorded process of a kind.

<a id="rule-kr-6"></a>**Rule KR-6: add no protobuf field.** A kind must add no field to a protobuf message ([kind author guide, KR-6](kind-author-guide.md#kr-6-add-no-protobuf-field)).
A kind must build each record from the present forms of a `Par`.

<a id="rule-kr-7"></a>**Rule KR-7: ship a kind as consensus code.** A kind must ship in a coordinated release of the node, and each validator must link the same kinds ([kind author guide, KR-7](kind-author-guide.md#kr-7-ship-a-kind-as-consensus-code)).
The registry reads no setting of the node, so no setting turns a kind on or off (section [12.1](#121-the-registry-of-space-kinds)).

<a id="rule-kr-8"></a>**Rule KR-8: keep each op byte and each name stable.** A kind must take each op byte from the ranges of rule RG-2 ([kind author guide, KR-8](kind-author-guide.md#kr-8-keep-each-op-byte-and-each-name-stable)).
After its first release, a kind must keep each op byte, each `NAME` of a store or of a discipline, and each alias.
The op byte gives a channel its id, and the config record of each stored space holds the two names (rule FA-2).

<a id="rule-kr-9"></a>**Rule KR-9: state the merge rule with the counter.** A discipline must state with `USES_COUNTER` whether two writes to one collection commute ([kind author guide, KR-9](kind-author-guide.md#kr-9-state-the-merge-rule-with-the-counter)).
A discipline whose result depends on the order of arrival must set `USES_COUNTER = true`.
Each of its operations then bumps the [collection counter](glossary.md#collection-counter) of its collection (rule OC-1).

## References

<a id="ref-bbg95"></a>[BBG95] H. Berenson, P. Bernstein, J. Gray, J. Melton, E. O'Neil, and P. O'Neil, "A critique of ANSI SQL isolation levels," in *Proceedings of the 1995 ACM SIGMOD International Conference on Management of Data*, ACM, 1995, pp. 1–10. [doi:10.1145/223784.223785](https://doi.org/10.1145/223784.223785)
