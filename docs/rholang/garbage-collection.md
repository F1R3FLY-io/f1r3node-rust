# Garbage Collection of Unforgeable Names

## Status

Opt-in only. Set `F1R3FLY_SCOPE_TRAPPED_GC=1` in the runtime's environment
to enable the sweep inside `RhoRuntimeImpl::create_checkpoint`. The
analysis, the sweep infrastructure, and the test suite ship as
foundation for future work, but the sweep stays off by default pending a
soak against the full system-contract corpus. See
[Limitations](#limitations-and-known-incomplete) for the specific
interaction that forced this gating.

The H1 invariant is machine-checked against bounded Rholang programs in
`formal/tlaplus/scope_trapped_gc/` — the post-fix TLC run is clean over
5,695 distinct states (depth-2 term universe, cost forms included), and
three registered negative controls (`payload_leak`, `body_mention`, and
`cost_form`) exhibit exactly the invariants the strict Rust classifier
rules out. The universal, axiom-
free proof is the Phase 2 Rocq mechanization tracked in
`docs/rholang/garbage-collection-formalization-plan.md`.

## Context

A Rholang name `N` is a **garbage name** when no future process can send on `N`
or receive on `N`. A process is a **garbage process** when it sends or receives
only on garbage names. A garbage process consumes rspace storage without any
chance of further communication.

Today the rspace tuplespace removes an entry only when a COMM event fires
(`rspace++/src/rspace/rspace/ops_produce.rs:130`). Every other entry remains.
Non-matching entries become permanent state at the next checkpoint, when
`create_checkpoint` writes the hot-store delta into the radix trie whose root
is committed to consensus (`rspace++/src/rspace/rspace/ispace_impl.rs:41`).

This document specifies a conservative heuristic that proves some fresh
unforgeable names garbage, and that lets rspace delete their stored
sends and continuations at the deploy boundary.

## Terminology

| Term | Meaning |
|---|---|
| **Forgeable name** | A quoted process `@P` whose underlying `Par` has only forgeable constituents. Any process can construct a forgeable name. `@1`, `@"s"`, `@[1,2]` are forgeable. |
| **Unforgeable name** | A `GUnforgeable` payload — `GPrivate`, `GDeployId`, `GDeployerId`, or `GSysAuthToken`. A deploy cannot construct the 32-byte id of a `GPrivate` minted by another deploy. |
| **Fresh unforgeable** | A `GPrivate` whose 32-byte id was produced by `Blake2b512Random::next()` during `eval_new`. |
| **Channel position** | A syntactic position in a `Par` whose value serves as the channel of a send or the source of a receive: `Send.chan`, `Receive.binds[*].source`, or a `Bundle.body` nested transitively inside one of those. |
| **Payload position** | Any position that carries a name as a value: `Send.data[*]`, `Receive.binds[*].patterns[*]`, `Match.target`, `Match.cases[*].pattern`, any `Expr` subterm, any `Connective`, the body of a bundle that is itself a value (not in a channel position). |

The user's three examples set the sanity targets:

1. `@1` is not garbage: any process can construct `@1` and send on it.
2. `new x in { x!(5) }` — the fresh `N` bound to `x` is garbage. No other
   process has `N`, nothing else sends on `N`, and the one parked send
   on `N` will never match.
3. `new x in { @1!(*x) }` — the fresh `N` is not garbage, because
   `*x` in `Send.data` lets any process that does
   `for (z <- @1) { P }` bind `z` to `N`.

## Heuristic H1: Strict Scope-Trapped Unforgeables

A fresh `GPrivate` `N`, minted by `new x in P` at `reduce.rs:eval_new`
(line 1348), is **scope-trapped in P** when every syntactic occurrence of
the bound variable `x` in the normalized body `P` lies in a *top-level*
channel position — reachable through par-composition, bundle channels,
nested `new.p`, match-case sources, if-branches, and the bodies of
signed terms (constructs that reduce immediately rather than park a body
in rspace).

Any mention of `x` inside a `Receive.body` disqualifies trappedness,
even when the receive's source is `x` itself. Receive bodies are stored
as parked continuations; a persistent receive combined with a nested
receive on a non-trapped channel can promote the inner mention into a
fresh send/receive outside the closure once the enclosing receive fires.
The walk short-circuits as safe whenever the subterm's cached
`locally_free` bitset has a zero bit at the target index.

**Cost forms (DR-138).** A mention of `x` in a cost signature
disqualifies trappedness. A cost signature is the signature of a signed
term `{% P %}[ s ]`, a cell of a token stack `s :: t :: ()`, or the
signature of a signed bind `for ({% y <- c %}[ s ]) { P }`. The runtime
stores each substituted signature with the data and continuations that
the term makes. The walk enters a signed body at the same index, because
the body runs at once in the same scope and space. A signed term or a
token stack in a channel position disqualifies trappedness.

### Safety Theorem (H1)

**If `N` is scope-trapped in `P` at the reduction of `new x in P`, then
in every reduction state reachable from `P[N/x]`, `N` appears only in a
top-level channel position (through par-composition, bundle wrappers,
nested `new.p`, match-case sources, if-branches, or the bodies of signed
terms). In particular, `N`
never ends up inside a parked `Receive.body`, so firing an unrelated
receive on a non-trapped channel cannot promote a reference to `N` into
a fresh send/receive.**

**Proof (induction on reduction steps).**

Let `R` be the set of reduction states reachable from `P[N/x]`. We prove
that in every state `S ∈ R`, every occurrence of `N` is in a top-level
channel position inside `S`.

- **Base.** `S = P[N/x]`. Capture-avoiding substitution preserves
  syntactic position. By scope-trappedness, every occurrence of `x` in
  `P` is in a top-level channel position (never inside a `Receive.body`,
  pattern, expression, or payload), so every occurrence of `N` in
  `P[N/x]` is likewise top-level channel.

- **Step.** Suppose the claim holds for `S`, and `S → S'` is one
  reduction step. The Rholang reduction rules that can introduce a new
  occurrence of `N` are:

  1. **β-substitution from a pattern match.** A receive
     `for (q_1, ..., q_n <- c) { K }` matches a send `c!(d_1, ..., d_n)`;
     the continuation `K` is substituted with each `q_i := d_i`. For a
     new occurrence of `N` to appear via `K[d_i/q_i]`, some `d_i` must
     contain `N` — but by hypothesis `N` appears only in channel
     positions, not in payloads, so no `d_i` contains `N`. Hence the
     step introduces no new `N` occurrences in `S'`, and surviving
     occurrences retain their structural positions.

  2. **Firing a parked receive.** A matched receive `for (…) <- c {K}`
     emits its body `K` into the reduction. For `K` to introduce an
     occurrence of `N`, the receive's body must have mentioned `N` —
     but strict scope-trappedness forbids `N` inside any `Receive.body`,
     so `K` cannot mention `N`. The receive's own channel `c` may or
     may not be `N`; either way the firing produces no new `N`
     occurrence outside the existing closure.

  3. **Match reduction.** `match t { p_i => K_i; … }` binds the pattern
     variables of the matching case from `t`. Introducing `N` would
     require `t` or some `p_i` to contain `N`; both are payload
     positions forbidden by the hypothesis.

  4. **`new y in Q` reduction.** Allocates a fresh `M ≠ N`
     (`Blake2b512Random::next` yields a new 32-byte id); introduces no
     `N`.

  5. **COMM event.** Removes a parked send and continuation on some
     channel; cannot introduce any new term.

  No other rule changes the set of occurrences of `N`. The claim holds
  in `S'`.

By induction the claim holds in every `S ∈ R`. QED.

### Corollary: Sweep Correctness

Once the deploy's reduction graph has quiesced, any rspace entry keyed on a
scope-trapped `N` is deadlocked forever: its complementary entry would need
to come from a process that holds `N` as a value, but no such process can
exist by the theorem. Deleting the entry removes a deadlocked rendezvous
and changes no future observable behavior.

### Cross-Deploy Argument

`GPrivate.id` is 32 bytes from `Blake2b512Random::next()`
(`rholang/src/rust/interpreter/reduce.rs:1381`,
 `crypto/src/rust/hash/blake2b512_random.rs:169`), seeded from
deploy-unique material. A later deploy cannot produce the same bytes without
inverting Blake2b-512. Hence a scope-trapped `N` from deploy `D` cannot
re-enter via any deploy `D'`, and the induction above closes across deploy
boundaries.

## Position Classification Rationale

The walk calls a position **safe** only when a name in that position becomes
the *channel of a send or receive at runtime*, with no intermediate
computation that could duplicate or publish it.

| Position | Classification | Why |
|---|---|---|
| `Send.chan`, `Receive.binds[*].source` | safe | Consumed as the channel of a send or receive. |
| `Bundle.body` nested in a channel position | safe | A bundle on a channel is a wrapper that restricts polarity; the underlying value stays in a channel role. |
| `Send.data[*]` | unsafe | Becomes the matched datum `A` in a COMM, which binds it into the continuation's scope. |
| `Receive.binds[*].patterns[*]` | unsafe | A name reference in a pattern is matched against the sender's datum; a successful match binds the datum into the continuation scope. |
| `Match.target`, `Match.cases[*].pattern` | unsafe | Same pattern-binding argument as `Receive.patterns`. |
| `Expr` subterm (incl. `If.condition`) | unsafe | Expressions compute. An `EVar` can serve as a channel reference only when the channel position itself normalizes to `Par{ exprs: [EVar] }`; everywhere else the expression context is a value context. |
| `Connective` | unsafe | Pattern context. |
| `Bundle.body` as a value (not in a channel position) | unsafe | The bundle is a *value* and a receiver can `match` the bundle to extract the body. |
| Cost signatures (`CostSignedTerm.signature`, `CostStack.cells[*]`, `Receive.binds[*].cost_signature`) | unsafe | The runtime stores the substituted signature with a datum or a continuation. |
| `CostSignedTerm.body` | walked | The body runs at once in the same scope and space. |
| A cost form inside a channel | unsafe | It puts the name inside the key of a row. |

The walk is index-targeted: it asks only "does variable index `idx` appear
only in safe positions?". It uses `bitset_contains(&term.locally_free, idx)`
as the first short-circuit on every structural step, so it never descends
into a subtree that provably does not mention `idx`.

## Correspondence to Code

| Concept | File | Entry |
|---|---|---|
| Static analysis `is_scope_trapped(idx, par)` | `rholang/src/rust/interpreter/garbage.rs` | top |
| Trait `ChannelKeyProbe` | `rspace++/src/rspace/rspace_interface.rs` | near top |
| `impl ChannelKeyProbe for Par` | `rholang/src/rust/interpreter/garbage.rs` | end |
| Fresh id generation | `rholang/src/rust/interpreter/reduce.rs:1381` | `rand.next()` inside `eval_new` |
| Trapped-set field on reducer | `rholang/src/rust/interpreter/reduce.rs:302` | `trapped_gprivates` on `DebruijnInterpreter` |
| Analysis invocation | `rholang/src/rust/interpreter/reduce.rs:eval_new` | before `alloc` |
| ISpace sweep entry | `rspace++/src/rspace/rspace_interface.rs` | `sweep_trapped` |
| Sweep implementation | `rspace++/src/rspace/rspace/ops_sweep.rs` | `locked_sweep` |
| Checkpoint wiring | `rholang/src/rust/interpreter/rho_runtime.rs:create_checkpoint` | call `sweep_trapped` before `space.create_checkpoint` |
| Replay invariance | `casper/src/rust/rholang/replay_runtime.rs` | replay reaches the same `create_checkpoint`, deterministic sweep. |
| Cost-form checks | `rholang/src/rust/interpreter/garbage.rs` | `check_signed_term`, `signature_mentions` |
| Rocq classifier and its proofs | `formal/rocq/scope_trapped_gc/theories/ScopeTrapped.v` | `check_par`, `check_par_spec`, `pre_fix_counterexamples` |
| TLA+ cost-form runs | `formal/tlaplus/scope_trapped_gc/ScopeTrappedGC.tla` | `Unfold`, `H1_SeesCostForms` |

## Scope: Data-Only Sweep

The sweep in `locked_sweep` retires **data rows only** (step 1 of the
original three-step design). Continuations and join index entries are
left in place even when they are keyed on a trapped channel.

**Why data only.** The casper merger
(`rspace++/src/rspace/merger/state_change.rs:StateChange::new`) walks
each deploy's event log and, for every recorded consume, computes a
history pointer from the hashed channel list and looks up the matching
join record in the pre- or post-state history reader. Deleting join
records (or continuations whose sibling-prune would cascade into join
deletion) breaks that lookup: the merger panics with "Tuple space
inconsistency found: channel of consume does not contain join record
corresponding to the consume channels." The
`multi_parent_casper_should_estimate_parent_properly` regression
exhibits this when the sweep runs with continuation+join pruning.

**Why data rows are safe.** The merger reaches a data row via the
channel's hash directly and treats a missing row as "no data on this
channel" — consistent with the post-COMM state H1's safety theorem
holds for. Nothing in the merger walks data entries through an inverse
hash lookup the way it walks consumes through joins.

**What this gives up.** Space savings: parked continuations on trapped
channels (orphan receives) and their join registrations survive until
some other layer prunes them. The dominant space cost on trapped names
in practice is parked data (one row per `new x in { x!(v) }` pattern),
so the data-only sweep still reclaims the bulk of the garbage it was
designed to reach.

**Future extension.** A proper deletion of continuations and joins
requires either (a) teaching the merger to tolerate missing join
records or (b) a trie-level GC pass that drops dead subtrees past the
citation horizon (where the mergeable-channels GC already operates).
Neither is in scope for H1; both are tracked in
`garbage-collection-formalization-plan.md`.

## Limitations and Known Incomplete

**Why the sweep is opt-in.** Set `F1R3FLY_SCOPE_TRAPPED_GC=1` to enable
the sweep inside `RhoRuntimeImpl::create_checkpoint`. The data-only
narrowing clears the known multi-parent regression, but the sweep has
not been validated against the full rholang + casper integration suite
with the gate on. Flipping the default requires a soak against those
tests plus coordinated validator-version rollout (the sweep changes
committed state roots, so split enable/disable across validators
would diverge consensus).

**False negatives are the design choice.** Example:

```rholang
new x in {
  @"u"!(*x) |
  for (y <- @"u") { for (z <- y) { Nil } }
}
```

Semantically the only process that will ever receive `*x` is the local
`for (y <- @"u")`, and the only use of `y` in the continuation is as a
channel. `N` is ultimately garbage. H1 rejects this case because `*x` is in
a `Send.data` position; proving it safe would require an escape analysis
across processes.

**System unforgeables are excluded by construction.** `GDeployId`,
`GDeployerId`, and `GSysAuthToken` enter `eval_new` by the URN-injection
branch, not `rand.next()`. The analysis records only the indices of
rand-allocated binders.

**Replay must stay bit-exact.** The analysis is a pure function of the
normalized `Par` AST and the binder index. The trapped-set is drained at the
same deploy-boundary events in both play and replay. The sweep sorts
channel keys lexicographically (a `C: Ord` bound already required by
rspace) before issuing removes.

**Installed continuations and installed joins stay in place.** The existing
`remove_continuation` at `rspace++/src/rspace/hot_store.rs:572` guards
installed slot 0 and is a no-op there; our sweep reuses that path and
therefore cannot delete an installed entry.

**Soft checkpoint revert.** A deploy that fails or is reverted drains the
trapped-set so ids from an aborted deploy cannot be swept against a
successor deploy's hot store.

## GC Roots: Pinning from Rust-Side Callers

Some Rust-side callers hold references to unforgeable names that H1 would
otherwise classify as scope-trapped. The canonical case is an exploratory
deploy that **predicts** a `GPrivate` id via `Tools::unforgeable_name_rng`
(seeded from the deploy's RNG) and later reads on that channel; if the
sweep runs between the deploy that minted the name and the read, the data
is gone and the read blocks forever.

The sweep's deletion set is `drained_trapped_ids ∩ ¬pinned`, where `pinned`
is a counted registry owned by each `ISpace`. Rust-side callers pin an id
for the lifetime of a reference they hold.

### API

`rspace++/src/rspace/gc_roots.rs`:

- `GcRootRegistry::new() -> Arc<Self>`
- `GcRootRegistry::pin_by_key(&Arc<Self>, key: Vec<u8>) -> GcRootHandle`
- `GcRootRegistry::is_pinned_by_key(&self, key: &[u8]) -> bool`
- `GcRootRegistry::pinned_count(&self) -> usize`
- `GcRootHandle::release(self)` / `impl Drop for GcRootHandle`

Semantics:

- **Ref-counted.** Pinning the same key twice holds refcount 2; both drops
  must occur before the key becomes sweep-eligible again. Concurrent pins
  across threads compose.
- **RAII.** Dropping a `GcRootHandle` releases the pin. `release()` is an
  explicit early-release equivalent.
- **No-op unpin on unknown.** Releasing a never-pinned key is a no-op in
  release builds; `debug_assert!` fires in debug to catch mixed manual +
  Drop release.
- **Weak reference to the registry.** Handles hold `Weak<GcRootRegistry>`
  so long-lived handles don't keep a dropped space's registry alive.

`ISpace::gc_roots(&self) -> Arc<GcRootRegistry>` returns the space's
registry. `RSpace`, `ReplayRSpace`, and `ReportingRspace` override to
return their owned registry; `ChargingRSpace` in the rholang runtime
forwards to the wrapped space. The trait default returns a fresh empty
registry — matches the default no-op `sweep_channels`.

The rholang wrapper
`rholang::rust::interpreter::garbage::pin_unforgeable(&Arc<GcRootRegistry>, &Par)`
returns `Option<GcRootHandle>`, `None` when the par is not a bare
`GPrivate`. Sister helper `is_unforgeable_pinned(registry, par)` mirrors the
predicate. The API accepts `&Par` so future extensions (forgeable channels,
bundle-wrapped unforgeables) do not require caller signature changes.

### Usage pattern

```rust
use rholang::rust::interpreter::garbage::pin_unforgeable;

let predicted_chan: Par = /* bare GPrivate predicted via unforgeable_name_rng */;
let roots = runtime.reducer.space.gc_roots();
let _pin = pin_unforgeable(&roots, &predicted_chan);
// run the deploy that mints `predicted_chan`, then read from it…
// `_pin` drops here, releasing the pin for the next sweep.
```

### Play / replay determinism

Pins are Rust-side state and do not flow through the Rholang deploy payload.
The sweep's deletion set depends on pin state at each `create_checkpoint`;
a play/replay root agreement therefore requires the same pin state on both
sides. Current callers — exploratory deploys using
`capture_results_with_name`, `play_exploratory_par`, oracle readers — run
only in play contexts and do not participate in validation replay, so they
do not need to mirror pins. Callers that pin during a deploy whose
checkpoint gets replayed **must** mirror the pin onto the replay space's
registry at the matching point; otherwise the replay sweep will delete what
play's sweep skipped, and `check_replay_data` will fail.

A durable pin protocol (trace-log event replayed into the registry) is a
future extension; today the registry is explicitly ephemeral.

### Scope exclusions

- The registry is per-space; `RSpace::spawn()` gives the spawned space a
  fresh empty registry. Callers that want shared pins across a spawn must
  share the parent's `gc_roots` Arc explicitly.
- Pins only protect against the scope-trapped sweep. They do not affect
  any other rspace operation (produce, consume, install, soft-checkpoint,
  reset) — a pinned entry is still freely deletable through the normal
  consume path.

## Future Extensions (Separate Design Docs)

- **H2: Bundle0 wrapping.** An occurrence of `x` wrapped only in
  `bundle0{ *x }` is read- and write-locked in principle; a stronger,
  still-conservative heuristic could allow this position as safe. Needs
  care around `match` deconstruction of bundles.
- **H3: Mark-and-sweep reachability from forgeable roots.** A deploy-end
  pass could classify any name not reachable from forgeable channels or
  system unforgeables as garbage. Requires determinism analysis and a
  reachability graph over all stored datums and continuations.
- **H4: Flow-sensitive escape analysis.** Prove that a received name is
  only ever used in channel position in the receiver's continuation. Covers
  the user's example 3's "u" shape when the receiver is trivial.

## Verification

- `cargo test -p rholang garbage::` — unit battery on `is_scope_trapped`.
- `cargo test -p rholang scope_trapped_` — deploy-through-checkpoint
  integration tests.
- `cargo test -p casper replay_determinism_scope_trapped` — play-vs-replay
  state-root equality.
- `cargo nextest run -p rholang --lib -E 'test(/garbage::/)'` — the unit
  battery, the cost-form tests, and the proptests that bind the classifier
  to Rocq `check_par`.
- `cargo nextest run -p rholang --test garbage_collection_spec` — the
  integration tests, including the cost-form runs.
- `bash scripts/check-scope-trapped-gc-ALL.sh` — the Rocq build and its
  three closed capstones.
- TLC on the four configurations in `formal/tlaplus/scope_trapped_gc/`:
  `MC_ScopeTrappedGC` has no violation, and each of the three `_pre_fix`
  configurations violates its named invariant.
- Manual: `just run-standalone` with a deploy of `new x in { x!(5) }`.
  Observe the sweep's tracing span and confirm the resulting state root
  matches the state root of an equivalent empty deploy.
