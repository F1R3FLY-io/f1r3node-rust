# f1r3lang on the CA line: hand-off note

Draft of 22 December 2026. Fields marked **TO FILL** are completed when the candidate commit is fixed.

## What is being handed off

A build of `f1r3node-rust` on the cost-accounting (CA) line in which f1r3lang theories can be installed by deploy, terms of those theories travel on typed channels, `where` conditions are checked and charged, and every theory has rholang's builtin types available as ground types.

| | |
|---|---|
| Repository | `F1R3FLY-io/f1r3node-rust` |
| Branch | `f1r3lang-ca/integration` |
| Commit | `4a884af60b793deaf35a40b884bf35085bee13ab` |
| Build feature | `f1r3lang-ddl` |
| mettail-rust | `f1r3lang-ca/trunk` at `e754e9a7` (code identical to `8617ef98`), seven crates pinned by revision |
| Compiler | stable Rust 1.97; no nightly features |
| Rooted in | ca-canary `59257ee1a`, through canary-sync |

This is the first of two drops. The second adds arithmetic and `++` in guards and a compile refusal for method calls in guards (see "Known limits").

## Requirements for a soak shard

1. **One commit for every node.** Every node is built from the commit above with `f1r3lang-ddl`. Mixed builds refuse each other.
2. **A fresh genesis.** This build is a new protocol version. It activates only at a fresh genesis; there is no switch to turn it on in a running network.
3. **No continuous integration is wired to these branches.** Tests were run by hand by the agent sessions, by the manager session, and on a single iMac for timing-sensitive tests. The STE Check, the reference checker and the full pre-push gate have not been run.

## What the build does

The finish line for this effort had six items. All six are met on the candidate.

1. **Install a theory by deploy.** `rho:f1r3lang:theory:install` takes a name and the theory's bytes. The grammar is admitted only if it is LALR(1) within three caps (below). A stored theory holds only what its author wrote.
2. **Typed channels and theory terms.** `new s : T in { ... }` declares a channel that carries terms of theory `T`. A term is written `` T:Sort`...` `` with `${x}` for a hole. Sort rules are enforced at compile: a term may not stand in an untyped position, a non-term may not be sent on a typed channel, a typed channel may not leave its deploy.
3. **The `where` form, charged by arrival.** A guard is paid for once, by its seal, when the datum arrives.
4. **Replay refuses a recorded COMM whose guard is false.**
5. **Generated formulae in `where` conditions**, checked at commit by the OSLF checker built from the theory.
6. **Builtin types as ground types in every theory.** See the next section.

## Ground types

Twenty-two types are available to every theory without declaration. A sort enters a theory's grammar only when the theory mentions it.

- **Scalars (15):** `Bool`, `Int`, `String`, `Uri`, `ByteArray`, `Int32`, `UInt8`, `UInt16`, `UInt32`, `UInt64`, `BigInt`, `BigRat`, `FixedPoint`, `Float64`, `Float32`.
- **Collections (6):** `List`, `Tuple`, `Set`, `Map`, `PathMap`, `Zipper`, each over the reserved element sort `F1r3langTerm`, written `List(F1r3langTerm)`, `Map(F1r3langTerm, F1r3langTerm)`.
- **Process (1):** the reserved sort `F1r3langProc`, opaque to every theory.

Rules a developer will meet:

- **Literals are written as rholang writes them**, and a literal's kind comes from the literal: `42` is an `Int`, `42i32` an `Int32`, `42n` a `BigInt`. There is no casting. `7` where an `Int32` is taken is a type error.
- **A ground value inside a term is stored as the rho value itself.** A written value and the same value through a hole are the same bytes.
- **`ByteArray` and `Zipper` have no written form** and enter a term only through a hole.
- **A sort over a builtin carrier is an alias** of the ground sort (`Scalar = String`). Giving a reserved name or an alias its own constructors is refused at install.
- **A rho value may fill a hole at a ground sort.** A value of the wrong kind fails the deploy with an error naming both kinds.
- **In a collection element**, ground scalars and nested collections are written inline. A term of any theory, a process, a `ByteArray` and a `Zipper` enter through a hole.
- **A bare ground value cannot be the whole term on a typed channel.** The top of a term is a constructor of the theory.
- **The sign.** Where a theory has its own minus, infix or prefix, and a signed literal is also possible, the theory's token wins. White space never changes the meaning.
- **Grouping is declared.** A theory gets parentheses only by declaring a production marked `grouping`, which leaves no node: `Group . t:Term |- "(" t ")" : Term grouping;`.

## Guards

A guard is one of two things, and the two cannot be mixed in one guard.

- **A rholang expression**, evaluated as rholang. Comparison (`==`, `!=`, `<`, `<=`, `>`, `>=`) works on all thirteen ordered kinds with the reducer's meaning and charge; `Uri` and `ByteArray` take `==` and `!=` only. Both sides of a connective are evaluated. An error makes the whole guard not hold, also under negation, and the deploy does not fail. On a receive that binds from a term pattern, mixed kinds, two `FixedPoint` scales, and ordering on an unordered kind are refused at compile.
- **A `where` condition of the form `c matches (...)`**, decided by the checker against the theory's generated logic.

## Consensus constants

These are fixed by the protocol version. Changing any of them changes which programs are accepted.

| Constant | Value |
|---|---|
| LALR(1) states per theory | 4,096 |
| LALR(1) kernel items per theory | 32,768 |
| Set unions in building a theory's table | 1,048,576 |
| Readings of a term's untyped holes | 64 |
| Term body length | 256 bytes |
| Hash for theories and term tags | BLAKE3 |

Every refusal text a deploy can receive is consensus. They are recorded in mettail-rust `docs/f1r3lang-ca/decisions/L-1.md`, items 38 to 48, and in the node's decision records under `docs/f1r3lang-ca/decisions/`.

## Charges added by this work

| Operation | Charge |
|---|---|
| Run-time kind test at a scalar hole (`^scalarOfKind`) | 10 for the call plus 1 match step |
| Run-time kind test at a collection hole (`^collectionOfKind`) | 10 plus 1 |
| Ground check of a collection's elements (`^elementGround`) | 10 plus 1 per value visited below the top |
| Ordering comparison in a guard | 14; 15 plus 1 per character beyond the first for a `String` |
| Equality in a guard | 23 for `Int` and `Bool`; by kind and size for the rest |

The three run-time checks have names that cannot be written in source. A match-case guard is evaluated without charge, as it was before this work.

Storage follows the v6 executor's rule: a datum's storage is charged to the seal current at the send and refunded to that seal at the COMM that removes it within the same run. Storage of a datum that outlives its run is paid for good.

## Known limits

The full list, with what retires each item, is the Technical debt tab of the workbook "f1r3lang on CA: found issues and technical debt" (TD-01 to TD-54). The ones a soak tester is most likely to meet:

- **In a guard, `++` never holds, arithmetic works on `Int` only, and no method call evaluates** (TD-52). `for (@((a, b), coll) <- chan where (a ++ b ++ coll) == targetColl) { P }` compiles and never fires. Inherited from the CA line. The second drop gives guards the reducer's arithmetic and `++` and refuses a method call in a guard at compile.
- **A `where` condition whose template has a collection in it is refused** (TD-54). Put the shape in the receive pattern instead.
- **A `where` condition on a sort that can hold a binder is refused** (TD-06), and behavioral tests on a sort that holds a collection are refused (TD-37).
- **A uri cannot be written inside a backtick term.** The uri's own backtick ends the term and rholang's parser refuses the deploy. Use the fenced form: ``` T:E```c(`rho:id:ab`)``` ```.
- **A `where` condition in a sequential receive (`;`) whose subject comes from the earlier bind compiles and then fails the deploy** with "Substitute error: Illegal Substitution". The join form (`&`) works. Reproduction: `f1r3lang-ca/F-two-bind-condition`. To be fixed in the second drop.
- **No casting between scalar kinds** (TD-47).
- **A grammar with more than 30 binary operators in one sort is refused at install** (TD-01). A sort per precedence level lifts this.
- **The stored form of a term is large**, 222 to 229 bytes per constructor (TD-08).
- **No optimization has been done.** A survey recorded 31 findings; none is built (TD-24). No throughput figure exists (TD-25).

## Found issues

The Found issues tab of the same workbook lists every defect found, inherited or ours, with how to reproduce it. Those bearing on a soak:

- **CA-33.** In a run that does not set the v6 executor's storage rule, a storage refund is booked to a different account depending on which side of a race triggers the COMM. The v6 executor sets the rule and is not affected; a committed two-payer test shows play and replay agree. Record and tests: `f1r3lang-ca/F-ca-33-refund-race`.
- **CA-30.** Under a meter that gates every seal, play and replay book the search charge to different accounts. Not on the v6 user-deploy path by reading.
- **CA-28.** A fixed-point literal's scale is unbounded: `1p65535` takes about 5 seconds to compile and `1p65536` panics the compile.
- **CA-32.** A guard ordered three scalar kinds where the reducer orders thirteen. Fixed in this build.
- **CA-29.** A typed channel could leave its deploy through a variable bound by `match` or `let`. Fixed in this build.
- **CA-31, CA-34.** Rholang's float comparison at signed zero; the uncharged match-case guard. Inherited, unchanged.

## How it was verified

The candidate `4a884af60` is one merge commit onto the previous candidate `1bd3114c9`. Its tree is `f1r3lang-ca/ground-integration-2` at `1b8b344b5` plus one test file. All commits are authored Lucius Meredith and all seven mettail pins are at one revision.

- **Session D, on the candidate itself:** 46 rholang suites and three casper filters (`f1r3lang` 10, `region_spec` 40, `forms_spec` 16): 678 passed, 0 failed, 1 ignored. On `1b8b344b5`, twice: 674 passed, 0 failed, both passes. The build with the feature off is clean.
- **Manager session, once, stable Rust, two cores, on that same tree with the test file:** 29 rholang suites, 460 tests, 0 failed. These cover install and admission, the sort and theory checks, the parser switch and forks, stored values, ground leaves and fills, collections written, parsed and with holes, `where` conditions end to end, guard comparison, the reducer, and seal records, guard seals and guard replay. The casper filters were not rerun by the manager.
- **A theory that mentions a builtin type and does not declare it** installs by deploy and round-trips a written literal for thirteen scalar kinds, `Uri` in the fenced form, `ByteArray` through a hole, and lists, sets, maps and tuples (`f1r3lang_undeclared_ground_sort_spec`, 4 tests).
- **Not run by anyone:** the node as a running shard, the STE Check, the reference checker, the pre-push gate.

- **Timing-sensitive tests, on a single iMac, on the candidate commit `4a884af60`, 22 December 2026:**

| Test | Result | Time |
|---|---|---|
| `multi_node::v6_order_then_execute::protocol_7_exposes_attested_data_continuations_and_a_completed_verdict` | pass | 22.48 s |
| `genesis::contracts::tree_hash_map_spec::tree_hash_map_spec` | pass | 16.75 s |
| `compile_time_spec`: `wide_terms_compile_in_time_linear_in_their_size` | pass | 5.38 s |

  On the previous candidate the first two took 20.51 s and 16.01 s on the same machine.

The acceptance suite, `rholang/tests/f1r3lang_ground_acceptance.rs` on `f1r3lang-ca/opt-T`, stood at 97 of 106 rows on its own branch after being moved onto real deploys; the nine failing rows are gated on the second drop or on work in hand. It has not yet been rerun on the candidate commit.

To rerun the core list, with `RUST_MIN_STACK=8388608` for the casper tests:

```
cargo test -p rholang --features f1r3lang-ddl \
  --test f1r3lang_theory_install --test f1r3lang_admission \
  --test sort_check_spec --test theory_check_spec \
  --test f1r3lang_where_e2e --test f1r3lang_oslf \
  --test f1r3lang_written_scalar_spec --test where_guard_spelled_leaf_spec \
  --test f1r3lang_collections_parsed_spec --test f1r3lang_hole_in_a_set_spec \
  --test guard_comparison_spec \
  --test seal_record_spec --test guard_seal_spec --test guard_replay_spec
cargo test -p casper --features f1r3lang-ddl f1r3lang
```

## Where the design is written down

- Ground types and collections: `docs/f1r3lang-ca/design/ground-types.md` and `collections-in-terms.md`, on `f1r3lang-ca/N-1-collections-note`.
- Each tranche's decisions: `docs/f1r3lang-ca/decisions/` in the node and in mettail-rust.
- The stored-form ladder adopted for a later phase: `docs/f1r3lang-ca/design/stored-form-ladder.md`.
