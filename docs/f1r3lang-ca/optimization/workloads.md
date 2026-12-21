# OPT-P workloads W1–W7

The optimization survey measures seven workloads. Each is a single deploy,
played and then replayed in process; the harness asserts that play and
replay reach the same post-state root, so a workload is a valid measurement
target and not a behaviour change. Each is parametrized by a size `n`.

Source of truth: [`rholang/tests/opt_workloads.rs`](../../../rholang/tests/opt_workloads.rs).
Baseline counts from the workspace: [`scripts/opt-P/counts-baseline.md`](../../../scripts/opt-P/counts-baseline.md).
Timing runs happen on Meredith's hosts, not in a session workspace.

Run the correctness tests:

```
cargo test -p rholang --features f1r3lang-ddl --test opt_workloads
```

Run the baseline count report (counter feature on):

```
cargo test -p rholang --features "f1r3lang-ddl shared/perf-counters" \
  --test opt_workloads -- --ignored --nocapture baseline
```

## Shared pieces

- `PAD` is a fixed run of spaces appended inside a `Pattern` literal so the
  pattern term parses to a stable shape across sizes.
- `pattern(text)` builds `RegexNullable:Pattern`<text><PAD>``.
- `RETURNS_YES` is a generated-logic condition over the `RegexNullable`
  theory that evaluates to a match (used as a where-guard body in W6).
- `THEORY` is `RegexNullable`; `REGEX` is the theory source in
  [`rholang/tests/f1r3lang_oslf/regex_nullable.theory`](../../../rholang/tests/f1r3lang_oslf/regex_nullable.theory).
- A `where {% … %}[t1]` clause is a sealed receive: `t1` is the seal name,
  `{% … %}` the guard body. Sealed and where-guarded receives book gated
  work on the payer ledger (`seal_phlo`), not on the deploy `cost`.

W3, W4 and W6 install and use the theory, so the suite is gated on the
`f1r3lang-ddl` feature.

## Definitions

Each workload below gives the shape of one of its `n` parallel parts; the
deploy is the `n` parts composed in a wide par inside a `new`.

### W1 — plain COMMs

`n` plain COMMs in a wide par, each on its own channel. No seal, no guard.

```
@"c{i}"!({i}) | for (@x <- @"c{i}") { @"w1-done"!(x) }
```

Probes the base COMM path: arrival, match, commit, continuation, with no
charging apparatus engaged.

### W2 — sealed COMMs

`n` sealed COMMs under one seal `t1`, each with a compound continuation body
(two sends). The guard body is the constant `{% true %}`.

```
@"s{i}"!({i}) | for (@x <- @"s{i}" where {% true %}[t1]) { @"w2-a"!(x) | @"w2-b"!(x + 1) }
```

Probes the sealed-receive path and guard-charge records (`guard_charges`
scales 1:1 with `n`) with a trivial guard, isolating the seal/charge
machinery from guard cost.

### W3 — theory install

Install the `RegexNullable` theory of size `n` via
`rho:f1r3lang:theory:install`.

```
new install(`rho:f1r3lang:theory:install`), ack in {
  install!("RegexNullable", "<theory-hex>".hexToBytes(), *ack) | for (@_ <- ack) { Nil }
}
```

Probes the installation path (parse-through-to-term and store writes of a
grammar). The "large" size currently reuses the same regex theory; a
genuinely larger install awaits a bigger admitted grammar (System F,
App-left) from Session D's `f1r3lang-ca/L-2-admission`.

### W4 — theory terms on a typed channel

`n` sends and receives of theory `Pattern` terms on a channel typed to the
theory (`s : RegexNullable`). Each part pairs a receive matching a
`Pattern`-shaped term with a send of `pattern(".*")`.

```
for (@RegexNullable:Pattern`${c}<PAD>` <- s) { @"w4-done{i}"!(true) }
s!(RegexNullable:Pattern`.*<PAD>`)
```

Probes matching of theory terms on a typed channel, with no guard.

### W5 — boolean-guarded where, fired by arrival

`n` where-receives with a boolean guard `x == {i}`, each fired by a matching
arrival. Seal name `t1`.

```
for (@x <- @"g{i}" where {% x == {i} %}[t1]) { @"w5-done"!(x) } | @"g{i}"!({i})
```

Probes the arrival-driven guard path with a cheap boolean guard. `seal_phlo`
scales linearly with `n`.

### W6 — generated-logic where on a typed channel

`n` where-receives whose guard is a generated-logic condition
(`RETURNS_YES`) over the theory, on the typed channel `s : RegexNullable`.

```
for (@RegexNullable:Pattern`${c}<PAD>` <- s where {% <RETURNS_YES> %}[t1]) { @"w6-done{i}"!(true) }
s!(RegexNullable:Pattern`.*<PAD>`)
```

Probes the heaviest per-arrival cost in the set: the generated-logic guard.
`seal_phlo` grows super-linearly in `n` (3,524 → 24,086 → 402,188 across
1/4/16), so this is the first place to point the allocation and hashing
counters once the call sites land. (The earlier 687 → 6,870 → 93,432
figures were unforgeable-only filtered — they left out the produce-storage
charge on the deployer wallet — and are withdrawn; see P-006 and the
baseline withdrawal note.)

### W7 — mixed block

A single deploy combining three sub-blocks of `n` parts each: plain COMMs,
sealed COMMs with a trivial guard, and boolean-guarded where-receives. Seal
name `t1` shared across the sealed and guarded parts.

```
@"m{i}"!({i})  | for (@x <- @"m{i}") { @"w7-plain"!(x) }
@"ms{i}"!({i}) | for (@x <- @"ms{i}" where {% true %}[t1]) { @"w7-seal"!(x) }
for (@x <- @"mg{i}" where {% x == {i} %}[t1]) { @"w7-guard"!(x) } | @"mg{i}"!({i})
```

Probes the three paths together; its `produces`/`consumes` are three times a
single-path workload's at the same `n`.

### W8 — n data on one channel, one waiting receive

`n` sends on one channel and a single receive that matches only the highest
value, so the receive's search scans all `n` stored data.

```
@"w8c"!(0) | @"w8c"!(1) | … | @"w8c"!(n-1) | for (@{n-1} <- @"w8c") { @"w8-done"!(true) }
```

For Session Q's suspect 1 (a receive's search matches every stored datum on
its channel and clones it). `produces` is `n`, `consumes` is `1`.

### W9 — term size

`n` send/receive pairs, each on its own typed channel, of a Monoid `Elem`
term of `k` constructors. The receive pattern is the same ground term, so
each pair fires one COMM. `k` varies over 3, 31, 127; `n` is held at 4.

```
new s{i} : Monoid in { s{i}!(Monoid:Elem`<k-term>`) | for (@Monoid:Elem`<k-term>` <- s{i}) { @"w9-done{i}"!(true) } }
```

A Monoid term is `One` (`1`) and `Mult` (`(x*y)`); a right-nested chain of
`m` Mults has `2m+1` constructors, so k=3/31/127 is m=1/15/63. W9 is the only
workload that varies term size; its `cost` rises with `k` (461 / 1,357 /
4,429 at k=3/31/127) while `comms` stays 4. It installs the Monoid theory
(the others use RegexNullable).

### W10 — receive matches every datum

`n` data on one channel with a receive whose pattern is a bare variable, so
every datum matches (where W8's pattern matches only one). For Q: the pass
sees `n` candidates and the search matches every stored datum.

```
@"w10c"!(0) | … | @"w10c"!(n-1) | for (@x <- @"w10c") { @"w10-done"!(x) }
```

`produces` is `n` plus the continuation; `consumes` is 1; one COMM fires.

### W11 — join fed by an arriving send

A two-channel join with `n` data on one channel and a single send arriving on
the other. For Q. **Two deploys over shared named channels**, so the join is
genuinely waiting when the send lands and only the second deploy is measured:

```
# deploy 1 (setup, UNCOUNTED): parks the join + n data; c2 empty, nothing fires
@"w11c1"!(0) | … | @"w11c1"!(n-1) | for (@x <- @"w11c1" & @y <- @"w11c2") { @"w11-done"!(x) }

# deploy 2 (MEASURED): the send arriving at the waiting join
@"w11c2"!(0)
```

In a single deploy the receive is reduced after the sends, so it measures a
receive arriving at a join; splitting it this way measures a send arriving at
a waiting join — the case Q asked for.

The measured deploy (the send) at `n = 1 / 8 / 32 / 64`:

| n | produces | consumes | comms | cost | seal_phlo |
| --- | --- | --- | --- | --- | --- |
| 1 | 2 | 0 | 1 | 12 | 325 |
| 8 | 2 | 0 | 1 | 12 | 390 |
| 32 | 2 | 0 | 1 | 12 | 614 |
| 64 | 2 | 0 | 1 | 12 | 913 |

`consumes` is 0 (the join was installed in deploy 1); `produces` is 2 (the `c2`
send and the continuation's `@"w11-done"` send); one COMM fires; the deploy
`cost` is constant at 12. `seal_phlo` (search + storage) grows with `n` — the
search over the `n` candidates. The finer counts Q wants — matcher calls,
datum clones, store reads — need the rspace++/reducer counter call sites on
Q's branches; they are not present in the opt-P layer, so the apparatus here
reports only the columns above.

## Seeding

Each deploy in the harness draws a fresh seed, so `new` names never repeat
across deploys in one runtime. With a fixed seed, repeated deploys reuse the
same `new` names and data pile up on shared channels, distorting counts.

## Sizes

The baseline report uses sizes `[1, 8, 32, 64]` for the non-theory
workloads and `[1, 4, 16]` for the theory workloads (W3/W4/W6). The wide-par
workloads overflow a default test-thread stack past size ~96; the timing
scripts raise it with `RUST_MIN_STACK`.
