# The declared limit of a firing

**Status.** Implemented in step 6 of the `ca-canary` merge of 2026-11-25.
[DR-140](../cost-accounting-decision-records.md#dr-140--the-ca-canary-merge-of-2026-11-25-the-declared-limit-of-a-firing-step-6)
records the decision. Where this page and the record differ, the record
governs.

**Scope.** This page describes the code of the declared limit as it is now.
It covers the limit on the wire, its sources, the plan of a firing and the
holds. It also covers the firing scope, the buffer of produce and consume, the
firings of the close, the record and stack safety. The item numbers are the
item numbers of DR-140, which the code notes also cite.

**Sources.** Lines 365 to 385 and line 413 of the F1R3Lang cost-accounting
paper (see [References](#references)). Greg's decisions
[FX-19](../../../rev-stacks/decisions/FX-19.md) and
[FX-21](../../../rev-stacks/decisions/FX-21.md). The meter that runs each
envelope is the subject of
[The execution meter of protocol 6](protocol-6-execution-meter.md).

## Why a firing has a bound

Rholang programs are processes of the reflective higher-order calculus of
Meredith and Radestock
([doi:10.1016/j.entcs.2005.05.016](https://doi.org/10.1016/j.entcs.2005.05.016)).
A receive that a deployment stores stays in the tuple space after the
deployment ends. A later COMM can fire it, and its body then runs at the cost
of the owner of its seal. The deployment that caused the COMM does not pay
for that body. Without a bound, one COMM can thus make an owner pay any
amount.

The declared limit bounds each run of stored code (F:365). The owner knows
the most that one firing can cost before the firing runs. The COMM holds that
amount against the owner, so the owner can always pay it (F:368). The bound
counts the existing charges for COMMs and stored bytes. It adds no new charge
and no new measure.

## Terms

| Term | Meaning |
| --- | --- |
| COMM | One event of the tuple space. A send meets a receive on a channel, and the body of the receive runs with the data of the send. |
| Seal | A cost signature over a process. The seal $`\{P\}[s]`$ signs the process $`P`$ with the signature $`s`$, and $`s`$ names the owner of $`P`$. |
| Region | The record of one seal inside a stored term (`CostRegion`). A seal over joined terms has one region for each term. |
| Unit region | A region of system code (DR-101). It never owes an owner charge. |
| Declared limit | The limit $`n`$ of a seal $`\{P\}[s \,;\, n]`$, in phlo. |
| Envelope | One signed deployment of protocol 6. Its signers are the clients of its run. |
| Writer's limit | The signed phlo limit of the envelope that wrote a seal (F:365). |
| Client seal | A seal whose signer is a client of the running envelope. The client meter pays its charges at once. |
| Purse set | The purses that pay for one owner signature: one purse, or the vault and the atoms of a compound. Its custody key names it. |
| Gated seal | A seal whose signer is not a client and resolves to a purse set. |
| Firing | One run of the body of a stored continuation after a COMM, when the seal of the continuation is gated. |
| Plan | The bound, the payer and the holders of one firing (`FiringPlan`). |
| Holder | A purse set that holds the bound of a firing at its price, from the COMM to the end of the run. |
| Payer | The holder that pays the bound when the firing is exhausted. |
| Firing scope | The task-local state that counts the owner charges of one firing (`FiringScope`). |
| Exhausted firing | A firing whose charges passed its bound or a hold. |
| Deferral | A produce or a consume inside a firing scope. It pays its introduction at once and runs after the firing. |
| Attempt | One recorded charge decision of a run: the introduction of a datum or a receive, or a COMM. |
| Play, replay | Play runs an envelope and records the run. Replay runs the record again and rejects a record that differs. |
| Fold | The pass over a record that computes the owner draws and the verdict of each firing (`OwnerFolding`). |
| Phlo, REV | Phlo measures work and stored bytes. REV is the token. A charge of $`u`$ phlo at the price $`p`$ costs $`u \cdot p`$ REV. |
| F:n | Line n of the F1R3Lang cost-accounting paper. |

## Symbols

| Symbol | Meaning |
| --- | --- |
| $`b`$ | The bound of a firing, in phlo. |
| $`n`$, $`m`$ | Declared limits, in phlo. |
| $`\bot`$ | No value. |
| $`\ell(\rho)`$ | The limit of the region $`\rho`$, or $`\bot`$ when the region has none. |
| $`H`$ | The holders of a firing. |
| $`p_{v}`$ | The price of the holder $`v`$, in REV for each phlo: the highest price that the plan records for it. |
| $`p_{\mathit{payer}}`$ | The price of the payer. |
| $`k_{v}`$ | The leaves of the signature of the holder $`v`$: 1 for one purse, and the number of atoms for a compound. |
| $`\mathit{hold}(w)`$ | The hold of the purse $`w`$: the sum of $`b \cdot p_{v}`$ over the holders $`v`$ whose purse sets contain $`w`$. |
| $`u`$ | The phlo that the firing used so far, with each region counted once. |
| $`r_{w}`$ | The REV that the firing drew from the purse $`w`$ so far. |
| $`B_{w}`$ | The budget of the purse $`w`$ in the run, fixed at the pre-state of the block. |
| $`i`$ | The index of the COMM attempt that opened a firing: its scope id. |

## Overview

![State diagram of one firing. A COMM whose continuation has a gated seal starts a candidate firing. The COMM takes the holds of every holder, all or nothing, or the owner refuses the COMM. The fired body runs in a firing scope that counts each owner charge. At the finish a firing within its bound bills what it used and spawns its deferred operations. An exhausted firing bills its payer the bound, drops its operations and fails the run.](../diagrams/firing-limit-lifecycle.svg)

*Figure 1. The lifecycle of one firing (items 5 to 11). Source:
[`../diagrams/firing-limit-lifecycle.puml`](../diagrams/firing-limit-lifecycle.puml).
Render it with `./render.sh firing-limit-lifecycle.puml` in
`docs/casper/theory/diagrams/`.*

A firing goes through five steps:

1. The run of the writer fills each seal that declares no limit with its signed phlo limit.
2. A COMM matches a continuation with a gated seal. `firing_plan` gives the bound, the payer and the holders.
3. The COMM holds the bound at the price of each holder, all or nothing. A shortfall refuses the COMM.
4. Dispatch runs the body in a firing scope. Each owner charge in the scope is one step of the firing.
5. At the finish, a firing within its bound bills its draws and runs its deferred operations.

An exhausted firing bills its payer the bound, drops its deferred operations,
and fails the run with `FiringExhausted` (F:375).

## The limit on the wire (item 1)

The protobuf messages of a stored term carry the limit, in
[`RhoTypes.proto`](../../../../models/src/main/protobuf/RhoTypes.proto):

| Field | Number | Type |
| --- | --- | --- |
| `CostSignedTerm.firing_limit` | 5 | `optional uint64` |
| `CostRegion.firing_limit` | 6 | `optional uint64` |

The limit is a part of the sort score of a term, so `fill_firing_limits` sorts
a filled term again. The equality and the hash of the model types read the
field. Two seals that differ only in their limits are thus two different
terms.

## Where the limit comes from (items 2 to 4)

![Activity diagram in three lanes. In the writer's deployment, the normalizer keeps a declared limit, and the fill gives each other seal the signed phlo limit. In the reducer, a signed term copies its limit into its region. An implicit seal takes the limit of the owner's innermost region, or the signed limit. At the COMM, firing_plan decides whether a firing exists and gives its bound, payer and holders.](../diagrams/firing-limit-plan.svg)

*Figure 2. Where the bound of a firing comes from, and how `firing_plan`
builds the plan (items 2 to 6). Source:
[`../diagrams/firing-limit-plan.puml`](../diagrams/firing-limit-plan.puml).
Render it with `./render.sh firing-limit-plan.puml` in
`docs/casper/theory/diagrams/`.*

### A declared limit is kept (item 2)

The normalizer reads a seal $`\{P\}[s \,;\, n]`$ and stores $`n`$ in
`firing_limit`
([`recognize.rs`](../../../../rholang/src/rust/interpreter/compiler/normalizer/cost_accounting/recognize.rs)).
Before step 6, the normalizer refused a declared limit (DR-138, P-LIMIT). The
refusal stays in the code as a comment, and the error variant
`DeclaredFiringLimitUnsupported` is disabled. The test
`a_declared_firing_limit_is_kept` checks the new rule.

Rule A flattens a seal whose body is solely one signed term
(`flatten_nested_signature`):

```math
\{\,\{P\}[t \,;\, m]\,\}[s \,;\, n] \;\longrightarrow\; \{P\}[s \otimes t \,;\, m]
```

Here $`s \otimes t`$ is the sorted compound of the two signatures. The result
keeps the inner limit $`m`$, not the lower of $`m`$ and $`n`$, because the
innermost seal bounds a firing (F:366).

### The writer's limit fills the other seals (item 3)

A seal that declares no limit takes the signed phlo limit of the envelope that
wrote it (F:365). It never takes the limit of a later envelope that fires it.
`fill_firing_limits` applies this rule to a whole term before the term runs.
In the literate form of Knuth
([doi:10.1093/comjnl/27.2.97](https://doi.org/10.1093/comjnl/27.2.97)), the
procedure has one main part and one part that pushes the positions of a
process.

```text
⟨Fill the limits of a term⟩ ≡
procedure FILL(term, writer_limit)
    filled ← false
    work ← [term]                          ▹ an explicit work stack, no recursion
    while work is not empty
        slot ← pop(work)
        if slot is a signature
            push the process of a quote or a name, and each element of a compound
        else                               ▹ slot is a process
            for each signed term t of slot
                if t.firing_limit = ⊥
                    t.firing_limit ← writer_limit
                    filled ← true
                push the signature and the body of t
            ⟨Push every other position of slot⟩
    if filled                              ▹ the limit is a part of the sort score
        sorted ← ParSortMatcher.sort_match(term)
        dismantle_term(term)               ▹ drops the unsorted copy without recursion
        term ← sorted

⟨Push every other position of slot⟩ ≡
    push the cells of each token stack
    push the channel and the data of each send
    push the patterns, sources and bind signatures, the body and the condition of each receive
    push the body and the injections of each new
    push the target, patterns, sources and guards of each match
    push the body of each bundle, the three parts of each conditional,
         the operands of each connective and the operands of each expression
```

The walk uses an explicit work stack, so a deep term cannot overflow the call
stack (item 12). The walk reaches every position of the term, so all the seals
of one text get the same limit. The sort runs only when the walk filled a
limit.

Five callers fill a term:

| Caller | Limit | Function |
| --- | --- | --- |
| Play, in native mode | The signed phlo limit of the envelope | `inj_attempt_inner` in [`interpreter.rs`](../../../../rholang/src/rust/interpreter/interpreter.rs) |
| Replay, once, before the evaluation | The same limit | `NativeReplayEnvironment::evaluate` in [`rho_runtime.rs`](../../../../rholang/src/rust/interpreter/rho_runtime.rs) |
| The gate of `casper` | The signed limit of the contract | `estimated_demand` in [`meter.rs`](../../../../casper/src/rust/v6/meter.rs) (DR-139 item 27) |
| The client of `casper` | The signed limit | `paying_wallets` in [`deploy_runtime.rs`](../../../../casper/src/rust/util/comm/deploy_runtime.rs) |
| The estimate | `u64::MAX` | `estimate_offered_term` in [`estimate.rs`](../../../../rholang/src/rust/interpreter/accounting/delta_sigma/estimate.rs) |

The estimate fills with `u64::MAX`, the largest value, so its sizes stay an
upper bound (`region_field_bytes`). The configuration of a run carries the
limit: `NativeRuntimeConfig::new` reads it from the signed contract. The
owner-only configuration of the close carries no limit.
`reset_for_native_execution` stores the limit on the budget, so it clears the
limit of an earlier run. Genesis does not fill. Its regions are Unit regions,
which never owe an owner charge.

### Regions take the limit (item 4)

When the reducer evaluates a signed term, the region of the term copies the
limit of the term (`eval_cost_signed_term`). A region that a fired body opens
is an implicit seal. `ReducerCore::implicit_firing_limit` gives its limit:

```math
\ell(\text{implicit region}) =
\begin{cases}
\ell(\text{innermost region of the owner}) & \text{inside a fired owner body,}\\
\text{the signed phlo limit of the running envelope} & \text{at top level (decision 51).}
\end{cases}
```

Bind regions and token stacks take no limit (FX-21). A system body of an
envelope opens its payer region with the signed limit, so a resolved payer
region carries that limit (R-1). A restored system residue keeps it
(`ResidueContext::with_firing_limit`). Each rebuild of a `CostSignedTerm`
copies `firing_limit`. So do the substitution, the lexical resolution, the
spatial matcher and `held_term`.

## Which firings are bounded (item 5)

A firing exists only when the seal of the stored continuation is gated
(FX-19). The innermost region of the seal is then an owner region whose
signature resolves to a purse set, and its signer is not a client.

| Seal of the continuation | Result |
| --- | --- |
| Unit regions only | No firing. System code owes no owner charge (DR-101). |
| A client seal | No firing. The client meter pays each charge at once. |
| A gated seal with a limit | A firing with a bound. |
| A gated seal with no limit | No firing. Only trusted code that no envelope filled has such a seal. |

The close has no clients, so every owner region of the close is gated, as
Greg's `CloseFunding` gives. Inside a firing, a charge under a client region
goes to the client meter at once. It does not count toward the firing.

## The plan of a firing (item 6)

`firing_plan` in
[`firing.rs`](../../../../rholang/src/rust/interpreter/accounting/firing.rs)
is a pure function of the stored continuation, the matched data and the
binding of the run. Two parts of the run call it, in play and in replay. The
participants hook calls it to take the holds at the COMM
(`construct_owned_comm`). Dispatch calls it again to open the scope
(`firing_scope` in
[`dispatch.rs`](../../../../rholang/src/rust/interpreter/dispatch.rs)). Both
calls see the same inputs, so they give the same plan.

**The bound.** Let $`R`$ be the regions of the seal of the continuation. Rule
B1 (`seal_firing_limit`, FX-21 decision 2) gives the limit of a seal over
several regions. The own seal of the body takes precedence (`own_seal`):

```math
b \;=\;
\begin{cases}
\ell(\textit{own seal}) & \text{if the body is solely one gated signed term,}\\[2pt]
\min\{\, \ell(\rho) : \rho \in R,\ \rho \text{ is not a Unit region},\ \ell(\rho) \neq \bot \,\} & \text{otherwise.}
\end{cases}
```

The minimum of an empty set is $`\bot`$, and a bound of $`\bot`$ opens no
firing. An own seal is a body that is solely one signed term. That term is not a
token-stack body (`is_stack_body`), and its signature resolves to a gated
purse set (`comm_transferee`).

**The payer.** The payer is the purse set of the own seal. Without an own
seal, it is the purse set of the seal of the continuation.

**The holders** (decision 129, F:368). The holders are the purse set of the
continuation, the payer, and each gated owner that the body names.
`resolved_signatures` in
[`region.rs`](../../../../rholang/src/rust/interpreter/accounting/rev_stack/region.rs)
gives the static signature of each owner that `resolved_owners` finds. This
static walk keeps each seal whose owner resolves without a run of the body.

```text
⟨Plan of the firing that a COMM starts⟩ ≡
function FIRING_PLAN(binding, continuation, data)
    if the continuation has no ParBody or no seal: return ⊥
    owner ← SEAL_SIGNER(seal)              ▹ the signer, its price, the limit by rule B1
    if owner = ⊥ or owner is a client: return ⊥
    owner_purses ← LOCATE(binding, owner.signature)
    if owner_purses = ⊥: return ⊥
    own ← OWN_SEAL(body, data)
    b ← own.limit if own ≠ ⊥, else owner.limit
    if b = ⊥: return ⊥                     ▹ trusted code: no firing
    holders ← empty map from custody key to holder
    ⟨Add the holder owner_purses at the price owner.price⟩
    payer ← key(owner_purses)
    if own ≠ ⊥
        ⟨Add the holder own.purses at the price own.price, else owner.price⟩
        payer ← key(own.purses)
    for each signature σ in RESOLVED_SIGNATURES(body)
        if σ is canonical, not Unit and not a client, and LOCATE(binding, σ) = ps ≠ ⊥
            ⟨Add the holder ps at the price owner.price⟩
    return (b, payer, the holders in ascending custody order)

⟨Add the holder ps at the price q⟩ ≡
    if holders has key(ps): holders[key(ps)].price ← max(holders[key(ps)].price, q)
    else: holders[key(ps)] ← (ps, q)
```

A holder that appears twice keeps its highest price. A body-named owner with
no recorded price takes the price of the owner of the continuation. The
record labels this rule an inference.

## The holds at the COMM (item 7)

The participants hook puts the plan in `OwnerCommExtras.firing`.
`hold_shares` in
[`owner_funding.rs`](../../../../rholang/src/rust/interpreter/accounting/owner_funding.rs)
turns the plan into one owner share for each holder $`v`$. The share has the
usage $`k_{v} \cdot b`$, the amount $`k_{v} \cdot b \cdot p_{v}`$, and no COMM part.
The meter multiplies the usage of a region by its leaves in the same way, so
each purse of the holder takes $`b \cdot p_{v}`$: one purse, each atom of a
compound, or the funded joint wallet of a compound once.

*Amended on 2026-11-30 (R-17,
[DR-141](../cost-accounting-decision-records.md#dr-141--the-run-bound-and-the-firing-bound-count-each-region-once-r-17)).*
A compound seal does not split the charge (F:296), and the bound is held
against the wallet of each owner (F:368). Before the change the share had the
usage $`b`$ for every holder. So the atoms of a compound split the hold, and a
bound that did not divide by the leaves refused the COMM
(`FiringLimit.nc_split_hold_refuses_an_odd_bound`).

One allocation then takes the share of the COMM, the shares of its restorations and the
holds, in that order. The transferee test (A5) follows, so it sees the holds
drawn. The allocation is all or nothing (F:367). For each purse $`w`$ it
tests

```math
\mathit{holds}_{w} + \mathit{draws}_{w} + \mathit{need}_{w} \;\le\; B_{w},
```

where $`\mathit{holds}_{w}`$ is what earlier holds took from $`w`$, and
$`\mathit{draws}_{w}`$ is what other charges of the run drew from $`w`$. The
need $`\mathit{need}_{w}`$ is what this COMM takes from $`w`$, holds
included. The budget $`B_{w}`$ is fixed at the pre-state (DR-139 item 16). A
shortfall refuses the COMM with `CommRefused`, and the receive and the data
stay stored.

Holds last until the run ends, and they only grow. The end of a firing
releases nothing. So whether a set of plans fits does not depend on the order
of the COMMs. The lemma below states this for the holds alone, the rule that
`FiringHolds` states and that the property test
`the_holds_of_a_run_never_pass_its_share_whatever_their_order` checks. Replay
checks each recorded COMM in its recorded order all the same.

**Lemma 1 (order of the holds).** Let $`\mathcal{P}`$ be a finite set of
plans, and let each purse key $`c`$ have a share $`s(c)`$. The holders of each
plan have distinct custody keys, as `firing_plan` builds them. Offer the plans
one at a time to `FiringHolds::admit`. Then `admit` accepts every plan in one
order if and only if it accepts every plan in every order.

*Proof.* Let $`x_{j}(c) \ge 0`$ be the hold of plan $`j`$ at the key $`c`$,
with $`x_{j}(c) = 0`$ when $`c`$ is not a holder of plan $`j`$. If a hold of a
plan has no value, `admit` refuses that plan in every order, and both sides
of the claim are false. Otherwise, fix an order $`\pi`$, and let
$`S_{k}(c) = \sum_{j < k} x_{\pi(j)}(c)`$ be a prefix sum.

Assume that `admit` accepted every plan before position $`k`$. It adds each
hold of an accepted plan, so the held total of $`c`$ before position $`k`$ is
$`S_{k}(c)`$. Position $`k`$ accepts its plan exactly when
$`S_{k}(c) + x_{\pi(k)}(c) \le s(c)`$ for each holder $`c`$ of plan
$`\pi(k)`$. An addition that overflows also refuses the plan, and its true sum
exceeds every share, so the test reads the same.

So `admit` accepts all plans in the order $`\pi`$ exactly when
$`\sum_{j \le k} x_{\pi(j)}(c) \le s(c)`$ for each position $`k`$ and each
holder $`c`$ of plan $`\pi(k)`$. Let $`T(c) = \sum_{j} x_{j}(c)`$. This
condition holds exactly when $`T(c) \le s(c)`$ for each key $`c`$ that holds
in some plan:

- If $`T(c) \le s(c)`$, each prefix sum is at most $`T(c)`$, because each
  hold is at least 0. So each test passes.
- Conversely, let $`k^{*}`$ be the last position whose plan holds $`c`$. The
  plans after $`k^{*}`$ add 0 at $`c`$, so the test at $`k^{*}`$ reads
  $`T(c) \le s(c)`$.

The condition $`T(c) \le s(c)`$ does not mention $`\pi`$, so it holds for one
order exactly when it holds for every order. $`\blacksquare`$

## The firing scope (item 8)

When `firing_plan` gives a plan, dispatch runs the fired body inside a firing
scope (`run_in_firing` in
[`reduce.rs`](../../../../rholang/src/rust/interpreter/reduce.rs)). Every task
that the body spawns inherits the scope (`firing::inherit`). Each granted
charge that owner purses pay inside the scope is one step of the firing.

![Sequence diagram of one firing in play and in replay. In play the owner funding takes the holds at the COMM, and the recorder writes the COMM attempt with its firing field. Dispatch then opens the scope with the attempt index. Each owner charge carries the scope flag, and each produce or consume is a deferral. At the finish, a firing within its bound bills its draws and spawns its deferred operations, and an exhausted firing bills its payer the bound. In replay the fold gives each verdict first, and the live run must repeat the plan, the flags and the verdicts.](../diagrams/firing-limit-play-replay.svg)

*Figure 3. Play and replay of one firing (items 6 to 11, R3-8). Source:
[`../diagrams/firing-limit-play-replay.puml`](../diagrams/firing-limit-play-replay.puml).
Render it with `./render.sh firing-limit-play-replay.puml` in
`docs/casper/theory/diagrams/`.*

### One step of a firing

`firing_step` holds the rule of one step. The scope in play
(`FiringScope::owner_charge`) and the fold in replay (`OwnerFolding::scoped`) share
it, so both count a firing alike. A charge has the custody keys of the purses
that pay it, a usage, and a draw for each purse. The usage counts each region
once (`OwnerCharge::priced_once_usage`), so a firing under a compound seal
counts its work once against its bound (F:365), and each atom pays the full
charge through its draw (F:296).

*Amended on 2026-11-30 (R-17, DR-141).* Before the change the usage counted
each region once for each leaf. A firing of the bound 4 under a seal of two
leaves was exhausted by the work 3, although the hold of each atom covered it
(`FiringLimit.nc_leaf_count_exhausts_a_firing_within_every_atom_hold`; the test
`a_two_leaf_firing_counts_its_work_once_against_its_bound`).

```text
⟨One step of a firing⟩ ≡
function FIRING_STEP(state, plan, purses, usage, draws)
    if state.exhausted: fail FiringExhausted            ▹ exhaustion is sticky
    if some key of purses or of draws has no hold in plan
        EXHAUST(state); fail FiringExhausted            ▹ a purse that is no holder paid
    state.used ← state.used ⊕ usage                     ▹ ⊕ is a saturating sum
    for each draw (c, a) in draws
        state.rev[c] ← state.rev[c] ⊕ a
    if state.used > plan.bound or some state.rev[c] > plan.purse_hold(c)
        EXHAUST(state); fail FiringExhausted
    append draws to state.pending                       ▹ billed only at the finish

procedure EXHAUST(state)
    state.exhausted ← true
    clear state.pending and state.deferred              ▹ draws and operations are dropped
```

Here `purse_hold` gives $`\mathit{hold}(c)`$, which is a sum over the holders:

```math
\mathit{hold}(c) \;=\; \sum_{v \in H,\ c \in v} b \cdot p_{v}.
```

A compound holder contains its vault and each of its atoms, so each of them
can draw the hold of the compound. A charge that the holds cannot cover has no
draws. It exhausts the firing as well (`FiringScope::exhaust` in play,
`firing_exhaust` in the fold, request B2-1). A charge that no owner purse pays
never reaches the scope. `FiringScope::owner_charge` treats such a call as an
invariant violation.

**Lemma 2 (order of the charges).** Fix the multiset of granted charges of a
firing. Then the verdict of the firing, and the amount that the firing bills,
do not depend on the order of the charges.

*Proof.* Let the charges be $`k_{1}, \dots, k_{q}`$ in some order. Let $`U`$
be the saturating sum of their usages, and let $`R(c)`$ be the saturating sum
of their draws at the key $`c`$. A saturating sum of numbers that are at least
0 equals $`\min(\text{sum}, \text{maximum})`$, so $`U`$ and $`R(c)`$ do not
depend on the order. The claim is that the firing ends exhausted exactly when
one of these conditions holds:

- (A) a charge names a key that has no hold,
- (B) the static holds cannot cover a charge on its own,
- (C) $`U > b`$, or
- (D) $`R(c) > \mathit{hold}(c)`$ for some key $`c`$.

Conditions (A) and (B) read one charge. `hold_view_draws` allocates each
charge alone against the static holds, so (B) does not read the other
charges. If (A) or (B) holds for the charge at position $`j`$, the step at
$`j`$ finds the firing exhausted, or it exhausts it. If (C) or (D) holds and no
earlier step exhausted the firing, then every step added its charge. The last
step thus computes the full sums, and it exhausts the firing.

Conversely, a step exhausts the firing only by (A) or (B), or by a prefix sum
above its limit. A saturating sum only grows when it adds a term, because each
term is at least 0. The full sum is thus at least the prefix sum, so (C) or
(D) holds. The four conditions read only the multiset of charges, so the
verdict does not depend on the order.

For the amount, a firing within its bound accepts every charge, and the fold
bills them all. An exhausted firing bills $`b \cdot p_{\mathit{payer}}`$, which
does not read the charges. $`\blacksquare`$

The buffer exists for this reason. No COMM happens inside a scope, so the
tuple space cannot make the charges of a body depend on the schedule (item 9,
F:385). The property test
`exhaustion_does_not_depend_on_the_order_of_the_charges` checks Lemma 2.

### The scope id (R3-8)

The scope carries the index of the COMM attempt that opened it. That index is
the scope flag of every attempt in the scope, so the record ties each attempt
to its firing. `comm_scope` reads the link of the dispatched COMM, which the
recorder in play and the replay session note (`fired_comm`,
`note_fired_comm`, `dispatched_comm`):

| Link of the dispatched COMM | Scope |
| --- | --- |
| `Attempt(i)` | The scope opens with the id $`i`$ (`FiringScope::opened_by`). |
| No link | The scope opens with no id (`FiringScope::new`) and records no flag. Only the close has such COMMs, because the close keeps no journal. |
| `Retry(j)` | Invariant violation. A COMM recorded as a retry cannot open a scope. |
| `Precharged(r)` | Invariant violation. The precharge link belongs to an introduction. |

An invariant violation is a `BugFoundError`. The tests
`a_scope_carries_the_index_of_the_comm_attempt_that_opened_it` and
`a_comm_recorded_as_a_retry_cannot_open_a_scope` check the rule.

### The finish

```text
⟨Run a fired body in its scope⟩ ≡
function RUN_IN_FIRING(scope, body)
    own ← ScopeTask.enter(scope)                 ▹ the dispatching task counts as one task
    evaluated ← run body inside the scope
    drop own
    TASKS_ENDED(scope)                           ▹ waits until no inherited task runs
    errors ← []
    errors += CHECK_FIRING_VERDICT(scope.id, scope.is_exhausted)   ▹ replay only
    match FINISH(scope)
        Within(deferred):
            errors += SPAWN_DEFERRED_OPERATIONS(deferred)          ▹ in parallel
            errors += the error of evaluated, if any
        Exhausted:
            errors += the error of evaluated, unless it is FiringExhausted
            errors += FiringExhausted
    return AGGREGATE(errors)
```

A firing waits for every task that inherited its scope before it finishes.
`ScopeTask` counts the live tasks of a scope, and the last task that ends
wakes the waiter. While the firing waits, the task that waits does not count
in the progress of the evaluation. So replay detects a stall when all its live
tasks wait on recorded operations. The last task counts the
waiter again before it stops counting itself, so no false stall occurs between
the two.

The fold bills each firing at the end of the run (`finish_firings` in
[`budget_trace.rs`](../../../../rholang/src/rust/interpreter/accounting/native_phlo_rules/execution/budget_trace.rs)):

```math
\text{billed} \;=\;
\begin{cases}
\text{the accepted draws of the firing, with usage } u \le b & \text{within the bound,}\\
b \cdot p_{\mathit{payer}} & \text{exhausted.}
\end{cases}
```

`bill_firing` adds the billed draws to the debits of the run. The remaining
budgets do not change, because the COMM that opened the firing drew the holds
already. The fold also lists each firing with its usage (`NativeFiringUsage`).
The usage holds the id, the custody keys of the payer, the bound, the billed
phlo and the verdict. The id of a firing of a run is the event id of its COMM.

`FiringExhausted` is a user error, and it fails the whole run (F:375,
decision 132). The outcome of the envelope is `FiringExhausted`, and the
envelope pays its commitment. The payer of the firing pays the bound. Before
this rule, the run of R-14 ended `Ok` with an owner debit of 15,575 over the
bound. That run now ends in `FiringExhausted`, its debit is at most the bound
times the price, and replay agrees with play.

## The buffer of produce and consume (item 9)

Inside a scope, produce and consume leave the tuple space alone
(`defer_produce` and `defer_consume` in
[`reduce.rs`](../../../../rholang/src/rust/interpreter/reduce.rs)). Each one
charges the introduction bytes of its operation at once, inside the scope. It
then defers the operation, which later runs as already charged. No COMM
happens inside a scope. The `used` of a firing is thus the stored bytes that
its body introduces, plus the store charges of its stack payments.

```text
⟨Defer a produce inside a scope⟩ ≡
function DEFER_PRODUCE(scope, channel, data, persistent)
    REGISTER_INTRODUCTION(the produce)                  ▹ the introduction is charged now
    (deferral, rejected) ← SCOPE_VERDICT(observe_deferred_operation(produce, scope.id))
    if rejected: fail FiringExhausted                   ▹ the scope refused the charge
    if the owner refused the introduction: return       ▹ nothing is deferred
    scope.defer(λ. PRECHARGED(deferral, PRODUCE(channel, data, persistent)))
```

`defer_consume` defers a consume in the same way. The precharge link
(introduction tag 3, `Precharged`) names the deferral row, so the run skips
the second introduction charge. In `rspace++`, `observe_deferral`,
`defer_with_authority` and `finish_deferral` carry a deferral. A granted
deferral precharge completes only with `Deferred { firing }`.

A firing that ends within its bound spawns its deferred operations in
parallel (`spawn_deferred_operations`). The run drains their errors with no
cut: one failure does not stop the others (open question 16). A sequential order
stalls when an earlier operation waits for a later one. The test-only switch
`run_deferred_operations_in_sequence` shows this stall in replay, and
production builds do not have it. Exhaustion drops the deferred operations,
because a firing over its bound does no operations (FX-19). Stack payments
stay inline, as in Greg's code, and a scope flag marks each of their
attempts.

## Firings that the close sets off (item 10)

The close runs in owner-only mode with its close budgets (DR-139 item 20). A
firing that the close sets off is held, bounded and buffered like any other
firing. The close keeps no journal, so its firings have no scope id.
`close_firing` attaches a collection to each firing of the close, and
`RuntimeBudget::take_close_firings` takes the finished firings with their
usage (request R-10). The id of a close firing hashes a domain and the merged
random state of the dispatch, with BLAKE2b-256
([doi:10.17487/RFC7693](https://doi.org/10.17487/RFC7693)):

```math
\mathit{id} \;=\; \mathrm{Blake2b256}\big(\texttt{"f1r3node:firing:v1"} \,\|\, \mathit{merged\_rand}\big).
```

Here $`\mathit{merged\_rand}`$ merges the random state of the fired body with
the random states of its data, as dispatch merges them for the body
(`close_firing_id`). Two firings can have one id, so block record tag 22
keeps the close firings as a sorted multiset (`sort_close_firings` in
[`block_record.rs`](../../../../casper/src/rust/v6/block_record.rs)).

The record names one risk, K15. A firing that the close sets off and that
exceeds its bound fails the close, and the block is void (decision 134,
F:413). The envelope that stored the firing pays nothing. Greg's engine drops
every envelope of a block whose close failed (`release_voided`). F:413
returns them to the pool. The papers do not settle which rule applies.

## The record of a firing (item 11)

The record of a run holds the firing in two places: the budget recording
(version 5) and the operation journal (version 4), both in
[`wire.rs`](../../../../rholang/src/rust/interpreter/accounting/native_runtime/wire.rs).
Every integer is big-endian with a fixed width: `u8` is 1 byte, `u64` is 8
bytes and `u256` is 32 bytes. A byte string is a `u64` length and its bytes.

Each attempt of the budget recording ends with a scope flag. A COMM attempt
then has a firing field:

| Field | Bytes | Reader check |
| --- | --- | --- |
| Scope flag | `u8` 0 | The attempt is outside a scope. |
| Scope flag | `u8` 1, `u64` $`i`$ | Attempt $`i`$ comes earlier, is a granted COMM attempt, and has a plan (`scope_names_a_firing`). |
| Firing field | `u8` 0 | The COMM starts no firing. Introductions carry no firing field. |
| Firing field | `u8` 1, `u64` bound, `u64` payer index, `u64` count $`k`$, then $`k`$ holders | The count is at least 1 and at most the field limit over 34 (`firing_holder_limit`), and the payer index is below $`k`$. |
| Holder | byte string, `u256` price | The bytes decode to a signature that encodes to the same bytes and is canonical. |

Each row of the operation journal has an introduction link and a completion:

| Field | Tag | Meaning |
| --- | --- | --- |
| Introduction link | 3, `u64` row | `Precharged`: the row runs the deferral of an earlier row. The row number is below the row's own. |
| Completion | 4, `u64` firing | `Deferred { firing }`: the row is a deferral of the firing that attempt `firing` opened. |

The journal check
([`checked_operations.rs`](../../../../rholang/src/rust/interpreter/accounting/native_runtime/checked_operations.rs))
ties the rows to the firings:

| Rule | Function |
| --- | --- |
| A deferral row has an `Attempt` or `Retry` introduction, no footprint, no predecessors and no refusals. | `check_deferral` |
| Its firing is a granted COMM attempt before the introduction. For a retry, the firing index is below the `fresh_before` of the retry. | `check_deferral` |
| An `Attempt` introduction of a deferral row carries the scope flag of its firing. | `check_deferral` |
| A run row names an earlier deferral row with the same source, and no other run row names it. | `check_precharged` |
| A run row names only an accepted precharge of a firing that ended within its bound. | `check_run_rows` |
| Without a recorded limit, each such precharge has exactly one run row. A run that stops at a limit can lack a run row or truncate it. | `check_run_rows` |

The firing index of a completion counts in the evidence limits (DR-139 item
21). Close firings go in block record tag 22, as a sorted multiset.

**Replay** computes each firing again and rejects a record that differs
(F:383). The fold runs first. It rebuilds each plan from its recorded firing
field (`RecordedFiring::plan`). It gives the verdict of each firing by the
index of its COMM attempt (`ReplayFiringVerdicts`). The live run must then
match the record in three ways:

| Check | Function | Error |
| --- | --- | --- |
| The live plan equals the recorded firing field of the COMM attempt. | `check_firing_plan` | `NativeReplayError::FiringPlan` |
| Each live scope flag equals the recorded flag. | the replay session | `NativeReplayError::Scope` |
| Each live verdict equals the verdict of the fold. | `check_firing_verdict` | `NativeReplayError::FiringVerdict` |

The executor of `casper` classifies each of these errors as evidence against
the record (`ReplayFailureV6::Differs`).

## Stack safety (item 12)

Every walk of a term in step 6 uses an explicit work stack. `fill_firing_limits`
pushes the positions of a term on a vector, and `dismantle_term` drops a term
without recursion. In
[`region.rs`](../../../../rholang/src/rust/interpreter/accounting/rev_stack/region.rs),
the walk of the owners of a term visits them in the order of the recursive
walk. It keeps the static signature of each resolved owner (risk K13).

## Differences from Greg's code

Greg's code also compares the origin digest of a term with the digest of the
stored record. The `CostSignedTerm` of this branch has no origin, so this
check is absent (risk K12).

## Consequences

- A declared limit runs. A program that the normalizer refused with
  `DeclaredFiringLimitUnsupported` now runs.
- A filled seal stores its limit, so a seal has more stored bytes. The
  estimate counts a `u64::MAX` limit, so it stays an upper bound.
- A firing that exceeds its bound fails its whole run (F:375). The run pays
  its commitment, and the payer of the firing pays the bound.
- The owner pays the work of its stored code, up to the bound of each firing.
- The intermittent failure of the PoS test is gone (R-1). The test passes in
  10 of 10 repeated runs, against 3 of 10 before.

## Verification

The [Verification section of DR-140](../cost-accounting-decision-records.md#dr-140--the-ca-canary-merge-of-2026-11-25-the-declared-limit-of-a-firing-step-6)
lists every model, proof and test with its result. In short:

| Item | Model or proof | Tests |
| --- | --- | --- |
| Plan, bound and holds (items 5 to 7) | [`FiringLimit.tla`](../../../../formal/tlaplus/cost_accounted_rho/FiringLimit.tla) and [`FiringLimit.v`](../../../../formal/rocq/cost_accounted_rho/theories/FiringLimit.v) | `the_holds_of_a_run_never_pass_its_share_whatever_their_order`, `a_bound_stays_held_after_its_firing_ends` |
| Scope, buffer and record (items 8, 9 and 11) | [`NativeFiringRecord.tla`](../../../../formal/tlaplus/cost_accounted_rho/NativeFiringRecord.tla) and [`NativeFiringRecord.v`](../../../../formal/rocq/cost_accounted_rho/theories/NativeFiringRecord.v) | `replay_rejects_a_scope_flag_differing_from_the_live_scope`, `replay_follows_recorded_scope_verdicts` |
| System residue (item 4) | [`ResidueRestoreRegistration.tla`](../../../../formal/tlaplus/cost_accounted_rho/ResidueRestoreRegistration.tla) and [`SystemResidueFiringLimit.v`](../../../../formal/rocq/cost_accounted_rho/theories/SystemResidueFiringLimit.v) | `resolved_payer_regions_of_owner_comms_reach_no_firing_limit_reader` |
| Parallel deferred operations (item 9) | Control `SequentialDeferredRuns` of model 6.3 | `deferred_ops_spawn_in_parallel_replay_does_not_stall`, `sequential_deferred_runs_stall_native_replay` |
| Close firings (item 10) | none | `a_close_firing_id_hashes_the_domain_and_the_merged_random_state`, `the_close_keeps_its_firings_as_a_sorted_multiset` |

The TLA+ models rest on the temporal logic of actions
([doi:10.1145/177492.177726](https://doi.org/10.1145/177492.177726)), and TLC
checks them. The Rocq proofs are closed under the global context. The test `deferred_ops_spawn_in_parallel_replay_does_not_stall` needs
an out-of-order shape of the run rows. Its round count comes from a one-sided
Clopper and Pearson bound
([doi:10.1093/biomet/26.4.404](https://doi.org/10.1093/biomet/26.4.404)), as
DR-140 shows.

## Code map

| Part | File | Main functions |
| --- | --- | --- |
| Limit, plan, holds model and scope | [`firing.rs`](../../../../rholang/src/rust/interpreter/accounting/firing.rs) | `fill_firing_limits`, `seal_firing_limit`, `firing_plan`, `firing_step`, `comm_scope`, `close_firing_id` |
| Hold shares and the participants hook | [`owner_funding.rs`](../../../../rholang/src/rust/interpreter/accounting/owner_funding.rs) | `hold_shares`, `construct_owned_comm`, `hold_view_draws`, `implicit_firing_limit` |
| Dispatch of a fired body | [`dispatch.rs`](../../../../rholang/src/rust/interpreter/dispatch.rs) | `firing_scope` |
| Scope run and buffer | [`reduce.rs`](../../../../rholang/src/rust/interpreter/reduce.rs) | `run_in_firing`, `defer_produce`, `defer_consume`, `spawn_deferred_operations` |
| Replay verdicts | [`native_runtime.rs`](../../../../rholang/src/rust/interpreter/accounting/native_runtime.rs) | `check_firing_verdict`, `precharged`, `scope_verdict` |
| Fold of a record | [`budget_trace.rs`](../../../../rholang/src/rust/interpreter/accounting/native_phlo_rules/execution/budget_trace.rs) | `firing_verdicts`, `finish_firings` |
| Format of the record | [`wire.rs`](../../../../rholang/src/rust/interpreter/accounting/native_runtime/wire.rs) | `write_scope`, `write_firing`, `read_introduction` |
| Journal checks | [`checked_operations.rs`](../../../../rholang/src/rust/interpreter/accounting/native_runtime/checked_operations.rs) | `check_deferral`, `check_precharged`, `check_run_rows` |
| Replay of a plan | [`owners.rs`](../../../../rholang/src/rust/interpreter/accounting/native_runtime/checked_operations/trace/replay/owners.rs) | `check_firing_plan` |
| Deferral in the tuple space | [`operations.rs`](../../../../rspace++/src/rspace/replay_rspace/native_session/operations.rs) | `defer_with_authority`, `finish_deferral` |

## References

The F1R3Lang cost-accounting paper is in another repository:

| Field | Value |
| --- | --- |
| Repository | `F1R3FLY-io/publications` |
| Revision | `003fd75d8` (2026-11-06) |
| Path | `cost-accounting/f1r3lang-cost-accounting/f1r3lang-cost-accounting.tex` |
| URL | <https://github.com/F1R3FLY-io/publications/blob/main/cost-accounting/f1r3lang-cost-accounting/f1r3lang-cost-accounting.tex> |
| Lines that this page cites | 365 to 369, 375, 383, 385 and 413 |

1. Clopper CJ, Pearson ES. The use of confidence or fiducial limits
   illustrated in the case of the binomial. *Biometrika* 26(4):404-413,
   1934. [doi:10.1093/biomet/26.4.404](https://doi.org/10.1093/biomet/26.4.404).
2. Knuth DE. Literate programming. *The Computer Journal* 27(2):97-111,
   1984. [doi:10.1093/comjnl/27.2.97](https://doi.org/10.1093/comjnl/27.2.97).
3. Lamport L. The temporal logic of actions. *ACM Transactions on
   Programming Languages and Systems* 16(3):872-923, 1994.
   [doi:10.1145/177492.177726](https://doi.org/10.1145/177492.177726).
4. Meredith LG, Radestock M. A reflective higher-order calculus.
   *Electronic Notes in Theoretical Computer Science* 141(5):49-67, 2005.
   [doi:10.1016/j.entcs.2005.05.016](https://doi.org/10.1016/j.entcs.2005.05.016).
5. Saarinen M-J (editor), Aumasson J-P. The BLAKE2 cryptographic hash
   and message authentication code (MAC). RFC 7693, 2015.
   [doi:10.17487/RFC7693](https://doi.org/10.17487/RFC7693).
