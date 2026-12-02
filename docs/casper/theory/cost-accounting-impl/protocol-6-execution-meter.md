# The execution meter of protocol 6

**Status.** Implemented in step 5 of the `ca-canary` merge of 2026-11-25.
[DR-139](../cost-accounting-decision-records.md#dr-139--the-ca-canary-merge-of-2026-11-25-runs-gregs-protocol-6-pipeline-with-the-branchs-cost-accounting)
records the decision. Where this page and the record differ, the record
governs. Two points of step 5 are still open, and the section
[Parts that still change](#parts-that-still-change) lists them.

**Scope.** This page describes the meter that runs inside Greg's protocol-6
executor, as the code is now. It covers the meter policy, the classification
of an envelope, the gate, the payer rule, the plan and the owner budgets of a
run. It also covers play, the attribution of a COMM row, the failure classes,
the merge, settlement, replay and the faults. Item n means item n of the
DR-139 decision. Four companion
pages describe the parts below the meter:

- [The recording format of a protocol-6 run](protocol-6-recording-format.md): the evidence of each run and its limits.
- [The close of a protocol-6 block](protocol-6-close.md): the close holds, the close budgets, the close order and the close phlo.
- [The native REV cells under the meter](protocol-6-native-rev-cells.md): the stored bytes of the REV natives and their replay.
- [The declared limit of a firing](firing-declared-limit.md): step 6, the bound of each firing of stored code.

**Sources.** Lines 297 to 355, 368 and 413 of the F1R3Lang cost-accounting
paper and revision 28 of the stall-loop design (see
[References](#references)).
[DR-131](../cost-accounting-decision-records.md#dr-131--host-work-metering-is-removed-and-comms-are-the-only-metered-operation)
fixes the metered operations, and
[DR-113](../cost-accounting-decision-records.md#dr-113--exhaustion-of-the-signed-limit-is-a-classified-user-failure)
fixes the classes of exhaustion.

## Why the meter runs in Greg's executor

Revision 28 of the stall-loop design names run-to-completion execution, and
the merge that it forces, as the root of the stall (r28:95). Greg's protocol-6
pipeline orders first and executes after. A gate admits each envelope in
block order. Every admitted envelope then runs in parallel from the pre-state
root of the block. The merge keeps the runs in block order, settlement pays
for them and the close runs last.

The keystone ruling of 2026-11-24 combines this pipeline with the branch's
cost accounting (item 1). The branch supplies the meter, the shares of the
gate and the owner funding. Its merge-based pipeline retires. The meter counts only
COMMs and stored bytes (item 6). The merge adds no charge and no limit, and
it does not adopt Greg's compute charge, which the cost schedule of `dev`
prices.

## Terms

| Term | Meaning |
| --- | --- |
| Envelope | One signed deployment of protocol 6, in the v6.1 format (item 4). Its key is a `DeployIdV6`. |
| Pre-state root | The state root of a block before its runs. Every read of the gate and every run starts from it. |
| COMM | One event of the tuple space. A send meets a receive on a channel. |
| Phlo, REV | Phlo measures COMMs and stored bytes. REV is the token. |
| Signed limit | The phlo limit that the signers of an envelope sign. |
| Estimate | The static bound on the phlo of a term, lane by lane ([linear cost estimate](linear-cost-estimate.md)). |
| Lane | The charges of one cost signature. Its key is the lane hash of the signature. |
| Layer demand | The phlo that the estimate gives to one lane. |
| Commitment | The phlo that the gate holds for an envelope, and the REV that it holds on each paying wallet. |
| Payer | A wallet that pays for an envelope (`paying_wallets`). |
| Client lane | A lane that the payers of the envelope pay at once. |
| Owner | The signer of a seal whose lane is not a client lane. The owner pays for its stored processes (DR-135). |
| Owner purse | The wallet of an owner, or the vault and the atoms of a compound owner. |
| Owner table | The owner purses that one run lists, each with its budget and its funded byte. |
| Owner draw | What one run charges to one owner purse. |
| Joint wallet | The wallet of a compound signature. It pays once when it holds REV at the pre-state root (F:297). |
| Bound source | Whether the bound of a run is the estimate (`Certificate`) or the signed limit (`SignedLimit`). |
| Outcome | The recorded result of one envelope (`EnvelopeOutcome`). |
| Close | The system deploy that runs after settlement ([The close of a protocol-6 block](protocol-6-close.md)). |
| Play, replay | Play runs a block and writes its record. Replay runs the record again and rejects a record that differs. |
| Fault | A failure that states an absence on this node. The engine retries the block. |
| Difference | A failure of replay that is evidence against the block (`Differs`). |
| F:n, r28:n | Line n of the F1R3Lang cost-accounting paper, or line n of revision 28 of the stall-loop design. |

## Symbols

| Symbol | Meaning |
| --- | --- |
| $`R`$ | The pre-state root of the block. |
| $`L`$ | The signed limit of an envelope, in phlo. |
| $`\hat{B}`$ | The gate bound: the bound of a complete estimate whose lanes are all client lanes, in phlo. |
| $`\Delta`$ | The commitment of an envelope, in phlo. |
| $`p`$ | The signed phlo price of an envelope, in REV for each phlo. |
| $`s`$ | A lane of the estimate. |
| $`\mathit{demand}_{s}`$ | The layer demand of the lane $`s`$, in phlo. |
| $`w`$ | A payer of an envelope. |
| $`\mathit{mult}_{w}(s)`$ | The multiplicity of the payer $`w`$ in the lane $`s`$ (item 22). |
| $`\mathit{share}_{w}`$ | The phlo share of the payer $`w`$. |
| $`\mathit{need}_{w}`$ | The REV that the gate holds on $`w`$: $`p \cdot \mathit{share}_{w}`$. |
| $`\mathit{bal}_{R}(w)`$ | The REV balance of the wallet $`w`$ at $`R`$. |
| $`C_{k}(w)`$ | The REV that the first $`k`$ envelopes of the block commit on $`w`$. |
| $`N`$ | The number of envelopes in the block. |
| $`a \mathbin{\dot{-}} b`$ | Truncated subtraction: $`a - b`$ when $`a \ge b`$, and 0 otherwise. |
| $`\mathit{free}(W)`$ | The free amount of the wallet $`W`$: $`\mathit{bal}_{R}(W) \mathbin{\dot{-}} C_{N}(W)`$. |
| $`n`$ | The number of envelopes that the gate admits in the block, or 1 when it admits none. |

## Overview

![Activity diagram in five lanes. A block with slash records or unreadable terms is void before any run. Otherwise the executor classifies, gates and plans each envelope in block order at the pre-state root. The admitted runs play in parallel from the pre-state root. The merge keeps the runs in block order, and settlement pays the proposer and the compute wallet. The close runs last, and a failed close makes the block void for reason (d).](../diagrams/protocol-6-meter-pipeline.svg)

*Figure 1. The pipeline of one block (items 1, 2, 3, 11, 15 and 16).
Source:
[`../diagrams/protocol-6-meter-pipeline.puml`](../diagrams/protocol-6-meter-pipeline.puml).
Render it with `./render.sh protocol-6-meter-pipeline.puml` in
`docs/casper/theory/diagrams/`.*

The paper states the pipeline in four steps, gate, run, settle and end (F:337-348). The code follows
them in `execute_prior` and `execute_held` in
[`executor.rs`](../../../../casper/src/rust/v6/executor.rs). The pseudocode
below is literate, after Knuth
([doi:10.1093/comjnl/27.2.97](https://doi.org/10.1093/comjnl/27.2.97)). A
name in angle brackets stands for a fragment that a later section defines.

```text
⟨Execute one block⟩ ≡
function EXECUTE_PRIOR(R, block, prior)
    reason ← VOID_BEFORE_RUNS(block)          ▹ (b) slash records or (c) unreadable terms
    if reason ≠ ⊥: return the void record of the block, with the post root R
    executed ← ⟨Execute the runs of a block⟩
    order ← a new close order
    close ← CLOSE_GATE(R, executed, Play(order))
    (post, deploys) ← run the close from executed.settled_root under close
    fail the block if the close order holds a violation
    if a deploy of the close failed with a traced failure
        return the void record (d): post root R, the entries, the gate and the settlement
    return the block record: R, executed.mid_root, post, the entries, the gate,
        the settlement, the close order, the close firings and the close phlo

⟨Execute the runs of a block⟩ ≡
function EXECUTE_HELD(R, envelopes, prior)
    policy ← METER_POLICY(R)                  ▹ ⊥ when R holds no genesis policy
    inputs ← ⟨Classify each envelope⟩, with the prior status of each envelope
    mark the compound wallets that hold REV at R as joint wallets
    gate ← ⟨Gate the block⟩
    budgets ← OWNER_BUDGETS(gate)              ▹ free(W)/n, fixed at R
    for each envelope i, in parallel, at most workers runs at a time
        if gate admits envelope i
            effect[i] ← ⟨Run one admitted envelope⟩ with PLAN(inputs[i], gate[i], budgets)
        else
            effect[i] ← an empty effect
    return FINISH(R, inputs, gate, effects)    ▹ ⟨Merge the runs⟩, the outcomes, ⟨Settle the block⟩
```

The close and its void reason (d) are the subject of
[The close of a protocol-6 block](protocol-6-close.md). The rest of this page
follows the order of the pipeline.

## The meter policy (items 7 and 16)

`MeterSource` reads the policy once, from the genesis policy at the pre-state
root (`read_meter_policy`). A `MeterPolicy` holds the `ShardGenesisPolicy` and
the minimum price. The minimum price is the `min_phlo_price` of the shard
(deviation D3). A state with no genesis policy has no meter policy. Then every
envelope is `InvalidTerms`, and the close runs without a meter (D7).

`bind_contract` binds the contract of each run to the genesis schedule. A
contract whose minimum price, protocol version or shard differs from the
genesis policy gives invalid terms. An allocation failure while the
node binds the contract is a fault of the node, never invalid terms (item 15).

`MeterPolicy::record_room` is the record room of DR-114. It bounds the
external replies that a run records, and it is not a new limit (D18). Let
$`t`$ be the telemetry bytes of the replay limits, $`\ell`$ the bytes of the
deploy log and $`e`$ the total evidence bytes. Then

```math
\mathit{room} = \min\Bigl(\Bigl\lfloor \frac{t}{3} \Bigr\rfloor,\ \Bigl\lfloor \frac{\ell}{3} \Bigr\rfloor,\ \Bigl\lfloor \frac{e}{2} \Bigr\rfloor\Bigr).
```

`MeterPolicy::trace_limits` and `MeterPolicy::replay_limits` return the
production limits of protocol 6. They come from
[`production_limits.rs`](../../../../casper/src/rust/util/rholang/costacc/production_limits.rs).
After the combined deletion (item 29), this file keeps the trace, recording
and replay limits: `offered_funded_v6_trace_limits`,
`offered_funded_v6_recording_limits` and `offered_funded_v6_replay_limits`,
which returns `NativeFundedReplayLimits`. The deletion retires the limits of
the vault settlement and of its prepaid inventories and receipts. No limit
changes its value. A named constant keeps the 262,144 encoded authority
bytes of a native region, and `v6_recording_and_replay_share_exact_structural_caps`
checks the region bounds.

`MeterPolicy::record_room` takes no policy now. It is the one record room of
the meter and of the exploratory dry run, whose own copy retires with its
file.

## Classification and demand (items 16, 27 and 28)

`classify` in [`meter.rs`](../../../../casper/src/rust/v6/meter.rs)
classifies each envelope once. The screen and the gate use this one function
(D8). It parses the term with the normalizer environment of the envelope. A
term that does not parse is `Unparsed`.

For a term that parses, `estimated_demand` checks the signed controls and
binds the contract with the bound source `SignedLimit`. It fills each seal
that declares no limit with the signed limit (`fill_firing_limits`, item 27).
So the estimate reads the term that the run executes. It refuses an envelope
that selects no signer. It then runs the static estimate
(`linear_cost_estimate`) and takes the bound of each lane (`layer_bounds`).

The result is a `LaneDemand`:

| Field | Meaning |
| --- | --- |
| `bound` | $`\hat{B}`$ before the client test: the bound of the estimate when it is complete and no layer overflows. |
| `lanes`, `keys` | The owner and the layer demand of each lane, and its lane hash. |
| `funding_lane` | The lane hash of the funding signature of the envelope. |
| `foreign` | Whether some lane has no owner that the estimate resolves. |
| `seal_lanes` | The owner and the lane of each seal that the term resolves (`seal_lanes`). |

A rejection of the terms gives `InvalidTerms`. A fault gives an error of the
node, and the block stops. The classification also gives the named owners,
the sealed owner of a self-sealed envelope, and whether the term pays from a
bare stack.

### The commitment

A lane is a client lane when it is the funding lane or when its owner pays as
a client. An owner pays as a client when it is a payer. A compound that is not
a joint wallet also pays as a client when all its components are payers
(`client_owner`). The gate bound $`\hat{B}`$ exists only when the estimate is
complete, no lane is foreign and every lane is a client lane (`gate_bound`).
The commitment is

```math
\Delta = \begin{cases} \min(\hat{B},\, L) & \text{when } \hat{B} \text{ exists,} \\ L & \text{otherwise.} \end{cases}
```

A negative signed limit gives no commitment, and the gate refuses the
envelope as `InvalidTerms`. The paper writes the commitment as the smaller of
the signed limit and the static estimate (F:338). The code takes the estimate
only when it covers every lane as a client lane.

## The gate (items 2 and 28)

The gate admits the envelopes one at a time, in block order, at the
pre-state root (F:325, `gate_block` in
[`gate.rs`](../../../../casper/src/rust/v6/gate.rs)). It reads the balance of
each wallet once, at $`R`$. It never reads a balance that a run moved. Each
admitted envelope adds its commitments to the commitment table of the block.
A later envelope sees that table, so its free amount on a wallet is the
balance at $`R`$ less what earlier envelopes committed.

```text
⟨Gate the block⟩ ≡
for each input, in block order: entry ← ⟨Decide one envelope⟩
    if entry admits: add the commitments of entry to the table

⟨Decide one envelope⟩ ≡
function DECIDE(input)
    if input has a prior status: refuse with that status   ▹ AlreadyIncluded or Discarded
    if a cosignature is not valid: refuse InvalidTerms
    if the demand is Unparsed or InvalidTerms: refuse InvalidTerms
    if the funding intent does not decode: refuse InvalidTerms
    if its decoder could not allocate: fail the block      ▹ a fault of this node
    if the intent is not plain: refuse InvalidTerms        ▹ item 28: B2, B3 and Q6
    if a named owner is not admissible: refuse ForeignSignature
    Δ ← DELTA(input)
    if Δ = ⊥ or Δ > L: refuse InvalidTerms
    for each payer w of input
        need[w] ← p · SHARE(input, w, Δ)
        if the product overflows: refuse Overflow
    if the intent does not cover the needs: refuse InvalidTerms   ▹ item 28: B1
    for each payer w of input
        have ← BALANCE_AT_R(w) ∸ COMMITTED(w)
        if have < need[w]: refuse InsufficientFunds(w, need[w], have)
    admit with Δ, and with one commitment (w, need[w]) for each nonzero need
```

An intent is plain when it uses no grant (B2) and no conversion (B3). It also
has at least one source, no source permits a fee or carries a resource, and
its exposure covers $`p \cdot L`$ (`SignedIntent::plain`). An intent covers
the needs when its sources are exactly the payers. Each need must also be
within the hold cap and the debit cap of its source (`SignedIntent::covers`).

| Refusal | Reason |
| --- | --- |
| `InvalidTerms` | Unreadable terms, an invalid cosignature, an intent that is not exact, or no commitment. |
| `ForeignSignature` | The term names a wallet that the envelope neither signs nor holds (item 8). |
| `Overflow` | A need passes the token range. |
| `InsufficientFunds` | A payer has less free REV than its need. The entry names the wallet, the need and the free amount. |
| `AlreadyIncluded`, `Discarded` | The prior status of the envelope. |

A refusal charges nothing (item 28). Lemma 1 gives the safety of the gate,
which the model `FirstComeGate` checks as `NoOverdraft`.

**Lemma 1 (the gate never commits more than a balance).** For each wallet
$`w`$ and each $`k`$ with $`0 \le k \le N`$, $`C_{k}(w) \le \mathit{bal}_{R}(w)`$.

*Proof.* By induction on $`k`$. For $`k = 0`$, $`C_{0}(w) = 0`$. Assume
$`C_{k}(w) \le \mathit{bal}_{R}(w)`$ for every wallet, and consider the
envelope at position $`k+1`$.

- If the gate refuses it, it adds no commitment, so $`C_{k+1} = C_{k}`$.
- If the gate admits it, each payer $`w`$ passed the test
  $`\mathit{bal}_{R}(w) \mathbin{\dot{-}} C_{k}(w) \ge \mathit{need}_{w}`$. By
  the hypothesis the subtraction is exact, so
  $`C_{k+1}(w) = C_{k}(w) + \mathit{need}_{w} \le \mathit{bal}_{R}(w)`$.
- `paying_wallets` lists each payer once, so the entry adds at most one
  commitment to each wallet. A wallet that is not a payer keeps
  $`C_{k+1}(w) = C_{k}(w)`$.

So the claim holds for $`k+1`$. $`\blacksquare`$

The gate reads only $`R`$ and its own table, so a run can never change a
decision of the gate. The tests
`the_gate_ignores_balances_moved_by_earlier_runs` and
`no_run_sees_an_unsettled_gate` check this.

## The payer rule (item 22)

`paying_wallets` gives the payers of an envelope, in canonical order:

1. In a self-sealed envelope, the sealed owners pay. The deployer also pays when the term pays from a bare stack.
2. Otherwise each named owner pays through `paying_owners`, or the deployer when the term names no owner.
3. In case 2, the deployer also pays.

`paying_owners` maps a joint wallet to itself, any other compound to its
components, and a single owner to itself. It lists each payer once. The
record states the share of a payer $`w`$ as

```math
\mathit{share}_{w} = \min\Bigl(\sum_{s} \mathit{mult}_{w}(s) \cdot \mathit{demand}_{s},\ \Delta\Bigr).
```

The multiplicity $`\mathit{mult}_{w}(s)`$ is 1 for a joint wallet and for the
sealed owner. Otherwise it is the number of leaves of $`s`$ that $`w`$ owns.

The code computes the share in `LaneDemand::share`. Without a gate bound, the
share of every payer is $`\Delta`$. With a gate bound, the share adds
$`\mathit{demand}_{s}`$ for each lane $`s`$ whose owner is $`w`$. It also adds
it for each lane whose owner is a compound with the component $`w`$ that is
not a joint wallet. Then it takes the minimum with $`\Delta`$. The code adds
each lane once, so it agrees with the record when each owner holds at most
one leaf of each lane.

**Lemma 2 (a failed run pays its commitment).** Let an admitted envelope end
with the outcome `UserFailure`, `Exhausted`, `Overdrawn` or `FiringExhausted`.
Then settlement charges each payer $`w`$ exactly $`\mathit{need}_{w}`$ for the
envelope. The owner draws of the run come in addition.

*Proof.* `committed_rows` in
[`settle.rs`](../../../../casper/src/rust/v6/settle.rs) computes the share of
$`w`$ with `LaneBoundDemand`. The gate computed $`\mathit{share}_{w}`$ with the
same demand, the same input and the same $`\Delta`$, so the two shares are
equal.

The row splits the share as $`c = \min(u_{w}, \mathit{share}_{w})`$ and
$`b = \mathit{share}_{w} - c`$, where $`u_{w}`$ is the COMM phlo that the run
used for $`w`$. So $`c + b = \mathit{share}_{w}`$, and the row charges
$`p \cdot c + p \cdot b = \mathit{need}_{w}`$. The gate computed
$`\mathit{need}_{w}`$ without an overflow, so no product overflows. When
$`\mathit{need}_{w} = 0`$, the gate made no commitment and settlement makes
no row. $`\blacksquare`$

This is the rule of the paper: a failed run pays its commitment (F:352).

## The plan of a run

`meter::plan` turns the gate entry of an admitted envelope into a `RunPlan`:

| Field | Meaning |
| --- | --- |
| `delta` | $`\Delta`$, the run limit of the envelope. |
| `bound_source` | `Certificate` when $`\hat{B}`$ exists and $`\hat{B} \le L`$. Otherwise `SignedLimit` (DR-113). |
| `shares` | $`\mathit{share}_{w}`$ for each payer. |
| `lane_bounds` | The bound of each client lane: 0 for the funding lane, and the layer demand of each lane of the estimate. It is empty without a gate bound. |
| `client_lanes` | The funding lane, the client lanes, and the seal lanes of the owners that pay as clients. |
| `owner_room` | The room of the owner table: the funding sources of the envelope format, 64, less the number of payers. |
| `budgets` | The owner budgets of the block. |
| `joint` | The joint wallets of the envelope. |

A run that uses more than the bound of a lane in `lane_bounds` overran its
certificate (`lane_overrun`). So a certified bound binds every lane, not only
the total.

## Owner budgets (F:368, model M2)

`OwnerBudgets::new` counts the admitted envelopes $`n`$. The budget of an
owner purse $`W`$ is

```math
\mathit{budget}(W) = \Bigl\lfloor \frac{\mathit{free}(W)}{n} \Bigr\rfloor .
```

`BlockPurses::free` gives $`\mathit{free}(W)`$. It returns its read error, not
0 (item 15). Every run reads the same pre-state root and the same commitment
table, so the budget depends only on $`R`$. No run sees what another run drew.

**Lemma 3 (owner budgets never overdraw a wallet).** If each of the $`n`$
runs of a block draws at most $`\mathit{budget}(W)`$ from $`W`$, the runs
draw at most $`\mathit{free}(W)`$ together. With the commitments, the block
holds at most $`\mathit{bal}_{R}(W)`$ on $`W`$.

*Proof.* The draws total at most
$`n \cdot \lfloor \mathit{free}(W)/n \rfloor \le \mathit{free}(W)`$. By
Lemma 1 for $`k = N`$, $`C_{N}(W) \le \mathit{bal}_{R}(W)`$, so
$`\mathit{free}(W) = \mathit{bal}_{R}(W) - C_{N}(W)`$ exactly. Then
$`C_{N}(W) + n \cdot \mathit{budget}(W) \le \mathit{bal}_{R}(W)`$.
$`\blacksquare`$

The fold of each run checks the draws of the run against the budgets in its
owner table. The merge then checks the draws of all runs together with their
moves (item 11).

### The owner table of a run

A run starts with an empty owner table whose room is `owner_room`. The binding
of the run (`owner_binding`) gives the client lanes, the purse locator
`v6_purse_of`, the table and the pre-state source of the funded bit
(`OwnerFundingBinding::with_pre_state_funding`). While the run evaluates, the
binding notes each owner purse that it consults and the table does not list.

`take_notes` gives back the notes of the binding. It gives each
noted purse once, in ascending custody order. Of two notes with one custody,
the note with the smaller signature stays. `relist` then adds the noted
purses, up to the free room, each with its budget and its funded byte
(`OwnerBudgets::table`). The funded byte is 1 for a compound whose joint
wallet holds REV at $`R`$. The format of the table is in
[The recording format of a protocol-6 run](protocol-6-recording-format.md#the-owner-table-item-25).

## Play of one envelope (items 15, 16 and 25)

![Sequence diagram of one envelope in play and in replay. In play, the gate admits the envelope, and the meter evaluates it. The meter runs it again while it notes unlisted owner purses and its owner table has room. The fold checks the journal, and the meter measures the COMMs and the stored bytes. In replay, the meter builds the owner table from the record and folds the recorded journal before the evaluation. A difference in the stored-byte charge or the failure is evidence against the block, and the engine retries a fault of this node.](../diagrams/protocol-6-meter-play-replay.svg)

*Figure 2. Play and replay of one envelope. Source:
[`../diagrams/protocol-6-meter-play-replay.puml`](../diagrams/protocol-6-meter-play-replay.puml).
Render it with `./render.sh protocol-6-meter-play-replay.puml` in
`docs/casper/theory/diagrams/`.*

`Runs::run` in `executor.rs` prepares the runtime, and `meter::play` runs the
term:

```text
⟨Run one admitted envelope⟩ ≡
function RUN(R, envelope, reservations, plan, policy)
    runtime ← a pooled runtime at R
    HOLD(reservations)              ▹ the commitments of the block on each payer
    OPEN_JOURNAL()                  ▹ native moves of the run go to the journal
    metered ← ⟨Play one envelope⟩
    overdrawn ← JOURNAL_OVERDRAWN() ▹ the net totals of the run per wallet (F:354)
    journal ← CLOSE_JOURNAL()
    RELEASE(reservations)
    changes ← the changes of the runtime; give the runtime back
    return the effect: metered, journal, changes and overdrawn

⟨Play one envelope⟩ ≡
function PLAY(envelope, plan, policy)
    controls ← decode the signed controls, and check them against plan.Δ
    T ← an empty owner table with the room plan.owner_room
    loop
        binding ← OWNER_BINDING(plan.client_lanes, plan.budgets, T)
        checkpoint ← a soft checkpoint of the runtime
        evaluation ← EVALUATE(envelope, RUN_CONFIG(policy, controls, plan.bound_source, binding))
        fail the block on a funding read error or an error of the node
        reject the bitmask clears of the evaluation
        T' ← RELIST(plan.budgets, T, binding.TAKE_NOTES())
        if T' = ⊥: leave the loop
        revert to checkpoint, drop the event log, T ← T'
    fail the block if the run changed its base root
    metered ← ⟨Measure one run⟩
    add the event log of the run to metered.user_log
    if metered.failure ≠ ⊥: revert to checkpoint   ▹ a failed run writes nothing
    return metered
```

A new evaluation from the soft checkpoint is a relist. Each relist adds at
least one purse, and the room is finite, so the loop ends. The reservation of
a payer holds its commitments. A user native moves REV out of a wallet only
above its reservation. In the close it keeps the larger of the reservation and
the close hold (item 17).

```text
⟨Measure one run⟩ ≡
function MEASURE_RUN(evaluation, binding, plan, policy)
    require complete byte measurements, a phlo usage, a recording and a journal
    contract ← BIND_CONTRACT(controls, schedule, plan.bound_source)
    journal ← FOLD_JOURNAL(contract, recording, operations, binding)
    evidence ← the encoded recording and journal, and plan.bound_source
    measured ← the measurements of the run, by class and by region
    by_wallet ← CLIENT_USAGE(measured, keep each region that has no owner)
    overrun ← LANE_OVERRUN(measured, plan.lane_bounds)
    (comm_phlo, byte_phlo) ← NATIVE_KAPPA(the byte observations, binding)
    bound_denied ← some attempt is neither granted nor refused by an owner
    failure ← RUN_FAILURE(bound_denied, plan.bound_source, overrun,
                          journal.any_exhausted, EVALUATION_FAILED(evaluation))
    return failure, comm_phlo, byte_phlo, by_wallet, the owner draws of the journal,
           evidence and the firings of the journal
```

`fold_journal` checks the operation journal with the owners of the run
(`check_operation_journal_with_owners`). It gives the owner totals, the
firings and whether a firing is exhausted. The play meter gives the client
work of record tags 16 and 20 (`native_kappa`, item 16).

*Amended on 2026-11-30 (R-17,
[DR-141](../cost-accounting-decision-records.md#dr-141--the-run-bound-and-the-firing-bound-count-each-region-once-r-17)).*
The bound of the run counts each region once (`once_usage`). Each wallet of a
compound pays the full charge (F:296), and `native_kappa` sums the phlo of
the client wallets. So for a lane of several leaves, $`\kappa`$ can be more
than the commitment $`\Delta`$, while each wallet stays within $`\Delta`$.
The identity of the run, native usage equal to $`\kappa`$ plus the owner
usage, does not change, because both sides count each leaf.

`client_usage` charges the measurements of each region that has no owner. A
region of a lane goes to the payers of the lane owner (`paying_owners`). A
COMM measurement adds to the COMM phlo of the payer, and every other
measurement adds to its byte phlo. Each amount is the class weight of the
genesis schedule times the quantity.

Each reader of a COMM row, `client_usage` among them, reads only the pairs of
a measure and a region that pay. Item 14 decides these pairs, as the section
[The attribution of a COMM row](#the-attribution-of-a-comm-row-item-14)
describes.

An evaluation fails when it has an error or an economic failure
(`evaluation_failed`). A run whose evidence passes an evidence limit is a
`UserFailure` with the error `RecordingLimitExceeded` (item 21). The limits
are in
[The recording format of a protocol-6 run](protocol-6-recording-format.md#the-evidence-limits-item-21).

*Amended on 2026-12-01 (DR-139 item 15).* A replayed operation that the
record leaves out, with no recorded limit, is not an error that fails the
evaluation. It fails the completion check (`Unrecorded`). So the replay is
`Differs`, and it never reaches the comparison of the failure with the
record.

## The attribution of a COMM row (item 14)

A COMM row can join regions of different seals: the seal of the continuation
that the COMM fires, and the seals of its data. Item 14 (design C+) decides
which of these regions pays each measure of the row. It changes no measure
(C2-3) and adds no charge, limit or measure. Metering stays COMMs and stored
bytes (item 6, DR-131). The continuation does the work of the COMM, so its
regions pay every measure (F:241, F:256, F:264, r28:646). The surface of a
datum pays only its own cell (F:265).

![Activity diagram in five lanes. The COMM merges the resolved seals into one authority, and collapse (iii) keeps one own-origin region for each owner. The guard asks whether a region of the continuation side has units, and the rekey gives each persistent region a fresh identity. When the guard holds, the mask sets the bit of each data-side region. Play records the mask, and replay computes it again and fails with Observation on a difference. The helper pays gives every reader the same pairs.](../diagrams/protocol-6-comm-row-attribution.svg)

*Figure 3. The attribution of one COMM row (item 14). Source:
[`../diagrams/protocol-6-comm-row-attribution.puml`](../diagrams/protocol-6-comm-row-attribution.puml).
Render it with `./render.sh protocol-6-comm-row-attribution.puml` in
`docs/casper/theory/diagrams/`.*

### Terms of the attribution

| Term | Meaning |
| --- | --- |
| Region | One `CostRegion` in the authority of a recorded row. Its identity is its 32-byte `instance_id`. |
| Entropy identity | The identity that a region takes from the entropy of its occurrence and a discriminator (`cost_region`). |
| Rekey | The step that gives each persistent region a fresh identity from its identity and the occurrence of the COMM (`rekey`). |
| Continuation side | The regions of the seal of the continuation that the COMM fires, after the resolution of system residue. |
| Data side | The regions of the data seals that are not on the continuation side and that the collapse keeps. The test compares the identities before the rekey. |
| Cell | The Compute quantity of a region in a COMM row. The paper prices it at one phlo, at the price of the region (F:265, F:281). |
| Units | The leaf units of the signature of a region (`signature_leaf_units`). A Unit leaf adds 0. |
| Guard | The condition that some region of the continuation side has units above 0. The test reads the regions that the collapse keeps. |
| Membrane | One seal of one origin. Two surfaces are under one membrane only if they have one owner and one origin (F:204, decision 80). |
| Running deploy id | The 32-byte identity of the deployment that runs, the digest of its wire signature (`RuntimeBudget::deploy_id`). |
| Own-origin region | A region whose identity is identity (i) of the running deploy id (`has_origin_identity`). |
| Data-only mask | The field `data_only` of the observation of a COMM row (`ByteObservation`), with one bit for each region position. |

### Symbols of the attribution

| Symbol | Meaning |
| --- | --- |
| $`\rho_{0}, \dots, \rho_{q-1}`$ | The regions of the authority of a COMM row, in identity order after the rekey. |
| $`q`$ | The number of regions of the row. |
| $`\mathcal{C}`$ | The continuation side of the row. |
| $`\mathcal{D}`$ | The data side of the row. A region $`\rho_{i}`$ is in $`\mathcal{D}`$ when the rekey maps a data-side region to it. |
| $`u(\rho)`$ | The units of the region $`\rho`$. |
| $`g`$ | The guard of the row. |
| $`M_{i}`$ | The bit of the data-only mask for the region $`\rho_{i}`$. |
| $`\mu`$ | A measure of the row: its Compute quantity or one of its byte quantities. |
| $`o`$ | The 32-byte deploy id of a deployment. Rule (ii) uses the running deploy id. |
| $`\sigma`$, $`\pi`$, $`\theta`$ | The signature, the price and the firing limit of a region. |
| $`\mathit{native}`$, $`\mathit{client}`$, $`\mathit{owner}`$ | The phlo of the measures of a run, its client part and its owner part. |

### The rule

Each COMM row follows these rules:

1. Each region of the continuation side pays every measure of the row (F:241, F:256, F:264, r28:646).
2. When the guard holds, each region of the data side pays only its cell (F:265). The mask sets its bit.
3. When the guard fails, the mask is empty, and each region pays every measure, as in the base.
4. One membrane is one region, so it pays one cell (F:204, F:220, F:265, r28:628).
5. A compound region of the continuation side pays in full for each of its components (decision 24, r28:643).

The guard fails in three cases (F:267, decision 81). The continuation side is
empty, it is Unit genesis code, or it is foreign residue that does not
resolve. Identity (i), rule (ii) and collapse (iii), below, give rule 4.
Rule 5 is the cost of coordination. The mask has one bit for the whole
compound region, not one bit for each component. In symbols:

```math
g \iff \exists\, \rho \in \mathcal{C} .\; u(\rho) > 0,
\qquad
M_{i} = 1 \iff g \land \rho_{i} \in \mathcal{D},
\qquad
\mathrm{pays}(\mu, i) \iff \mu = \mathrm{Compute} \lor M_{i} = 0 .
```

A pair of a measure $`\mu`$ and a region $`\rho_{i}`$ pays exactly when
$`\mathrm{pays}(\mu, i)`$ holds.

**Example (datum peek).** The test
`a_peeked_datum_pays_its_writer_one_cell_and_the_client_the_bytes` runs this
shape. A client at the price 11 peeks a persistent datum that a storer at the
price 7 wrote. The receive of the client is the continuation side, and the
region of the datum is the data side.

The COMM of the row has the quantity 1, and its two byte quantities are 688
and 128. In this test the phlo of a pair is 5 times its quantity. So the
client pays the whole row, and the storer pays its cell:

```math
5 \cdot (1 + 688 + 128) = 4085, \qquad 5 \cdot 1 = 5 .
```

The row costs 4,090 phlo. The storer pays its cell of 5 phlo at its price 7,
a debit of 35 REV. The run uses 7,990 phlo. The client part, 7,985, and the
owner part, 5, cover it exactly. Before item 14 both regions paid every
measure, and the row cost 8,170 phlo (item 14, part (j)).

### Identity (i)

`origin_cost_region` in
[`authority.rs`](../../../../rholang/src/rust/interpreter/accounting/authority.rs)
gives a region for the code of the deployment $`o`$. The region has the
signature $`\sigma`$, the price $`\pi`$ and the firing limit $`\theta`$. Its
identity is:

```math
\mathit{id}(\sigma, o, \pi, \theta) = \mathrm{Blake2b256}\bigl(\delta
\,\Vert\, o \,\Vert\, \mathrm{be}_{32}(\pi) \,\Vert\, \mathrm{lim}(\theta)
\,\Vert\, \mathrm{le}_{8}(|\hat{\sigma}|) \,\Vert\, \hat{\sigma}\bigr)
```

- $`\delta`$ is the domain `f1r3node:cost-accounted-rho:origin-region:v1` (`ORIGIN_REGION_DOMAIN`).
- $`\mathrm{be}_{32}(\pi)`$ is the price as 32 unsigned big-endian bytes.
- $`\mathrm{le}_{8}(x)`$ is the number $`x`$ as 8 little-endian bytes.
- $`\mathrm{lim}(\theta)`$ is the byte 0 when the region has no firing limit. Otherwise it is the byte 1 and then $`\mathrm{le}_{8}(\theta)`$.
- $`\hat{\sigma}`$ is the identity encoding of the canonical signature (`signature_identity_encoding`). $`|\hat{\sigma}|`$ is its length.
- $`\Vert`$ joins byte strings. Blake2b256 is BLAKE2b with a 32-byte output ([doi:10.17487/RFC7693](https://doi.org/10.17487/RFC7693)).

The identity has 32 bytes, as the entropy identity has. So no stored byte and
no measure changes (C2-3). The preimage holds every term of the region: the
signature, the price and the firing limit.

So two regions with one identity have equal terms (`RegionTerms::matches`).
`has_origin_identity` computes the identity again from the signature, the
price and the firing limit of a region. The region is own-origin when the
result equals its identity.

*Amended on 2026-12-01 ([DR-146](../cost-accounting-decision-records.md#dr-146--received-data-runs-under-the-continuations-membrane-f305-rule-h-is-withdrawn)): a region records no caller.*
DR-146 removes `CostRegion.caller` (U1), so decision 1 has no case. Before,
the page said that the preimage holds every term except the caller. It also
said that decision 1 keeps each region with a caller off identity (i).

### Rule (ii): where a region takes identity (i)

A reducer opens its regions with identity (i) only when
`opens_origin_regions` holds (decision 2). Then `signed_region` calls
`origin_cost_region` with the running deploy id. Otherwise it gives the region
the entropy identity of its occurrence. Both functions are in
[`owner_funding.rs`](../../../../rholang/src/rust/interpreter/accounting/owner_funding.rs).
`opens_origin_regions` holds in two places:

1. At the top level of the running deployment.
2. In a fired body whose seal has an own-origin region (`fired_body_context`, `seal_is_own_origin`). It is not a system body or a fired owner body.

There, three kinds of region take identity (i). The implicit region of an
unsigned surface takes it with the implicit firing limit (`opened_region`).
The region of a signed term takes it with the firing limit of the term
(`eval_cost_signed_term`). The region of a signed bind takes it with no firing
limit.

Every other region keeps the entropy identity of its occurrence:

- A system body keeps it. In-deployment residue resolves to the payer region from the entropy (`resolve_system_residue`).
- The two cells of decision 85 rest on that rule (F:531).
- A fired owner body keeps it as the safe choice. Residual (f) records the effect.
- A fired body of an earlier deployment keeps it. Its seal does not compute again under identity (i) with the running deploy id.
  - A received process runs under the membrane of the continuation that runs it (F:305). Its regions take the identity of that context: identity (i) where rule (ii) applies, and the entropy identity elsewhere ([received data](#received-data-runs-under-the-continuations-membrane-f305)).
  - *Amended on 2026-12-01 ([DR-146](../cost-accounting-decision-records.md#dr-146--received-data-runs-under-the-continuations-membrane-f305-rule-h-is-withdrawn)): no process is held.* Before, the page named a held process of an earlier deployment in the bullet above. Its exception was a holder with the context signature, whose process ran inline (the same-signer verdict). The page also said that a held reducer keeps the entropy identity, except on path 1 of decision 9.
- *Amended on 2026-12-01 ([DR-146](../cost-accounting-decision-records.md#dr-146--received-data-runs-under-the-continuations-membrane-f305-rule-h-is-withdrawn)): a send records no caller.* The datum of a send takes the region that its context opens (`opened_region`), with the identity of that context. Before, the page said that the region of the `SendRecord::Caller` arm keeps the entropy identity (decision 1, `entropy_opened_region`). The arm and the function are now comments in the code.

### Collapse (iii)

`comm_authority` in
[`observation_construction.rs`](../../../../rholang/src/rust/interpreter/accounting/observation_construction.rs)
collapses the own-origin regions of one owner to one region
(`collapse_own_origin`). The collapse runs after the canonical merge and
before the mask and the rekey (decision 5).

- The owner of a region is the `signature_owner` of its signature.
- A region stays as it is when its owner fails, as a Unit owner does, or is compound.
- The collapse keeps the region of the continuation side when the owner has one there.
- Otherwise it keeps the region with the lowest identity, so the authority stays canonical.
- The deploy id comes from `ResidueContext::deploy_id`, which has the same source as rule (ii).

Identity (i) alone gives two regions for one membrane in two cases. A seal
`[d]` that names the deployer stays a Name signature after substitution. The
implicit region of the deployer has a Ground signature. A seal with a declared
limit also has a firing limit other than that of the implicit region. The
collapse makes each such pair one region.

```text
⟨Attribute one COMM row⟩ ≡
function COMM_AUTHORITY(continuation, data, identity, residue)
    seal_C ← the seal of the continuation, resolved for system residue
    seals_D ← the seal of each datum, resolved for system residue
    persistent ← the regions of each persistent seal among seal_C and seals_D
    merged ← MERGE_CANONICAL(seal_C, seals_D)         ▹ regions in identity order
    keys_C ← the identities of the regions of seal_C
    collapsed ← ⟨Collapse the own-origin regions⟩ of merged, keys_C and residue.deploy_id
    guard ← some region of collapsed with its identity in keys_C has units above 0
    keys_D ← the identities of seals_D that are not in keys_C and that collapsed keeps
    rekeyed ← REKEY(collapsed, persistent, identity)   ▹ a fresh identity for each persistent region
    if guard and keys_D ≠ ∅
        mask ← the bits of the positions in rekeyed of REKEYED_KEY(k), for each k in keys_D
    else
        mask ← empty                                  ▹ every region pays every measure
    return rekeyed, mask

⟨Collapse the own-origin regions⟩ ≡
function COLLAPSE_OWN_ORIGIN(merged, keys_C, origin)
    kept ← an empty map from an owner to a region
    for each region r of merged, in identity order
        if not HAS_ORIGIN_IDENTITY(r, origin): continue
        owner ← SIGNATURE_OWNER(r.signature)
        if owner fails or is compound: continue        ▹ a Unit owner fails
        if owner ∉ kept: kept[owner] ← r
        else if kept[owner] ∉ keys_C and r ∈ keys_C: drop kept[owner]; kept[owner] ← r
        else: drop r
    return merged without the dropped regions
```

### The mask in the record and in replay

`observe_comm` in
[`rho_runtime.rs`](../../../../rholang/src/rust/interpreter/rho_runtime.rs)
passes the mask to `reserve_comm_authority_canonical`. The recording keeps it
in the observation of the COMM attempt. Replay computes the mask again.
`authenticate` in
[`budget_trace.rs`](../../../../rholang/src/rust/interpreter/accounting/native_phlo_rules/execution/budget_trace.rs)
compares the observation with the recorded attempt through the derived
equality of `ByteObservation`. A difference fails the replay with
`NativeBudgetTraceError::Observation`.

The encoding of the mask is in
[The recording format of a protocol-6 run](protocol-6-recording-format.md#the-data-only-mask-item-14).

### One filter for every reader

The helper `pays` in
[`regions.rs`](../../../../rholang/src/rust/interpreter/accounting/native_phlo_rules/measurements/regions.rs)
decides each pair of a measure and a region position (decision 7). The
Compute quantity always pays. Any other quantity pays only when the bit of the
position is clear.

- `occurrences` and `indexed_occurrences` both filter through `pays`. So every reader gets the same pairs.
- The readers are `prepare`, the owner charge, the share sums and `native_kappa`.
- The client usage of the v6 meter (`client_usage`), the located demands and the acquisition read them too.
- `region_demands_filtered` refuses a non-canonical mask, and a mask on a row that is not a COMM (`NonCanonicalAuthority`).
- The item test of a stored receive takes the mask (`ItemTest::owner_charge`).
- So an owner that covers its cell and not the whole row is a candidate for a match (F:367).

The three sums of the identity below read the same filtered pairs, so the
identity holds exactly. The test
`occurrences_and_indexed_occurrences_apply_one_mask` checks the helper.

```math
\mathit{native} = \mathit{client} + \mathit{owner}
```

```text
⟨Decide one pair of a measure and a region⟩ ≡
function PAYS(measure, i)
    if measure is the Compute quantity: return true    ▹ each region pays its cell
    return bit i of the mask is clear                  ▹ least significant bit first
```

### The corrections of the red-team (decisions 1 to 8)

| Decision | Rule | Evidence |
| --- | --- | --- |
| 1 | *Amended on 2026-12-01 ([DR-146](../cost-accounting-decision-records.md#dr-146--received-data-runs-under-the-continuations-membrane-f305-rule-h-is-withdrawn)): no case.* No send records a caller, so no region of a caller keeps the entropy identity. A client-lane body that forwards foreign code to its own receive now completes. The COMM row of the forwarded datum has one cell, with the origin identity. Before, the page said that the region of the `SendRecord::Caller` arm keeps the entropy identity and its own cell. Without that rule, the forward failed with `RegionIdentityConflict`. | Test `a_client_body_forwarding_foreign_code_to_its_own_receive_pays_one_cell` in [`body_owner.rs`](../../../../rholang/src/rust/interpreter/accounting/native_runtime/tests/body_owner.rs). Before: `entropy_opened_region` and the test `a_client_body_forwarding_foreign_code_to_its_own_receive_keeps_todays_cells`. |
| 2 | Rule (ii) applies only at the top level and in own-origin fired bodies. A client contract from an earlier deployment pays its own cell. The code of the deployment that fires it pays another cell (F:204). | `fired_body_context`, `opens_origin_regions`. Test `an_earlier_client_contract_and_the_firing_deployments_code_pay_two_cells`. |
| 3 | `resolve_system_residue` resolves only the payer region of a system body. So it is not the reason to exclude fired owner bodies. Residual (f) records the effect of the exclusion. | `resolve_system_residue` in [`residue.rs`](../../../../rholang/src/rust/interpreter/accounting/authority/residue.rs). |
| 4 | Decision 4 drops the red-team risk about the refused set, and the co-signer test that rested on it. The set has the identity of an introduction as its key, not a region. Only a test reads it. | Part (g) of item 14. |
| 5 | Collapse (iii) takes the deploy id from `ResidueContext`. It skips failed, Unit and compound owners. It keeps the lowest identity on a tie. | `collapse_own_origin`. Test `collapse_iii_keeps_one_region_for_each_own_origin_owner`. |
| 6 | The version flag reaches `read_observation` and its callers. `observation_bytes` counts the mask only where the wire encodes it. Replay compares the observation through the derived equality. | `read_observation`, `observation_bytes`, `authenticate`. Decision 6 overturns red-team item 3(f). |
| 7 | Both iterators apply one mask through one helper. | `pays`. Test `occurrences_and_indexed_occurrences_apply_one_mask`. |
| 8 | The restored region tests 6(a) and 6(b) assert the owner-draw and charge rows, because `ExecutedBlock` has no `surfaces` field. The expired-grant test 6(c) asserts a sponsor draw of `U256::ONE`. | The model texts of D4 and `DataOwnerPaysCell` cite F:265. |

Item 14 does not adopt an optional byte payer for a row whose guard fails. It
stays part of residual (a).

### Received data runs under the continuation's membrane (F:305)

*Amended on 2026-12-01
([DR-146](../cost-accounting-decision-records.md#dr-146--received-data-runs-under-the-continuations-membrane-f305-rule-h-is-withdrawn)).*
This section replaces the section on held reducers (decision 9). DR-146
withdraws Rule H, so no value has a holder and no held reducer exists.
Decision 9, its three paths and residual (g') have no case.

Data that a COMM binds runs under the membrane of the continuation that
substitutes it. F:305 states the rule: "Data received at run time and
substituted into a continuation runs under the continuation's membrane".
Both forms of a COMM reduce to $`P\{@Q/y\}`$ under the seal $`t`$ of the
continuation (F:249, F:254). That seal pays for the work (F:241, F:256). So
a received process takes the regions of the body that runs it:

| Body that runs the received process | Identity of its regions |
| --- | --- |
| The top level of the running deployment | Identity (i), by rule (ii) |
| A fired body whose seal has an own-origin region | Identity (i), by rule (ii) |
| A fired owner body | The entropy identity, as the safe choice (residual (f)) |
| A fired body of an earlier deployment | The entropy identity |
| A system body | The entropy identity. The items that it leaves are residue (DR-101). |

A send of received code in an owner body is a surface of the owner (F:204,
F:265). It pays its cell under the membrane of the owner, as the other
surfaces of that body do. DR-146 gives the payer, the price, the bound and
the authority of each context.

The same-signer verdict of 2026-11-30 decided one case of this rule. There,
a receive of the client runs an earlier datum of the client inline. Its
regions take identity (i) where rule (ii) applies. DR-146 makes this the rule
for each received process.

[`CommRowAttribution.tla`](../../../../formal/tlaplus/cost_accounted_rho/CommRowAttribution.tla)
models a received process as the inline place. Its control
`InlineKeepsDatumOrigin` keeps the earlier origin of the datum. So it puts
one membrane in two regions, and `OneCellPerMembrane` refutes it.

The test `an_earlier_datum_of_the_same_signer_runs_inline_and_pays_one_cell`
in
[`owner_pays.rs`](../../../../rholang/src/rust/interpreter/accounting/native_runtime/checked_operations/trace/replay/session/execution/tests/owner_replay/owner_pays.rs)
runs in play and in replay. It measures one COMM: a send of 1 and a receive
with a `Nil` body, on a name of four characters. The row has one region of
identity (i) and pays 4,085. It is a test of `OneCellPerMembrane` for the
inline place.

Before, the page described decision 9 of 2026-11-29. A held reducer applied
rule (ii) only on path 1, a held variable or a held method target. Path 2, a
held term, and path 3, a process that a system body held for its caller, kept
the entropy identity. So a held term or a residue-held process of the running
deployment that met its own code cost two cells (residual (g')). The page
also named three tests of held reducers in `owner_pays.rs`.

### Consequences of the attribution

- Two equal keys in one seal now dedup in `extend_authority`. So nested seals of one signer in one deployment, with equal limits, store one region. Their state roots move. Protocol 6 is not active, so no live state changes.
- The metered measures of a row do not depend on the number of its regions. Only the recorded bytes and the purse count change, and DR-131 meters neither.
- The client part, the owner draws and the used phlo change where a data seal lies outside the continuation seal. The calibration of item 30 uses the values after this item.
- The two shape (b) expectations of [`located_authority_spec.rs`](../../../../rholang/tests/accounting/located_authority_spec.rs) change from 2 regions to 1.
- Decision 75 replaces decision 59 (1) of the papers (F:595, r28:646). Decision 59 (5) survives as decision 81 (F:530).

### Residuals of the attribution

Item 14 does not close these points. Greg's `3c5d4fe4c` has none of them.

- (a) When the guard fails, two or more data-side regions of different membranes each still pay the bytes.
- (b) Decision 85 counts two cells for genesis code, and the base charges one. A second cell is a new charge (DR-131), so the base stays.
  - *Amended on 2026-12-01 (DR-146):* (b) now also covers the items that a received process in a system body leaves. They are residue, and the firing deployment pays them (F:267).
- (c) Casper bills the cell of an earlier datum of the client at the current price, not its origin price.
- (d) Regions of an earlier deployment whose encodings or limits differ still count two cells in a later run. The later run cannot recover their origin.
- (e) The peek of a datum that is not persistent restores the datum. The owner of the datum pays the introduction bytes of the restoration (R9).
- (f) Internal COMMs of undecorated fired owner bodies cost two cells. So do the internal COMMs of the earlier-origin bodies of the client.
- (g') *Amended on 2026-12-01 (DR-146):* this residual has no case, because no term or process is held. Before, the page said that a held term or a residue-held process of the running deployment that meets its own code costs two cells.

F:288 charges storage once, when a run leaves it. A later ruling decides
whether the run of the peek in residual (e) pays these bytes, or nobody pays
them again.

## Failure and outcome (items 6 and 15)

`run_failure` gives the failure class of a run. The first row that applies
wins:

| Order | Condition | Failure |
| --- | --- | --- |
| 1 | A bound denial under `Certificate`, or a lane overrun | `Certificate` |
| 2 | An exhausted firing ([step 6](firing-declared-limit.md)) | `FiringExhausted` |
| 3 | A bound denial under `SignedLimit` | `SignedLimit` |
| 4 | An evaluation error or an economic failure | `User` |
| 5 | None of these | no failure |

A bound denial is an attempt that the bound refused and no owner refused.
`outcome` then combines the gate verdict, the failure, the overdraw and the
merge:

| Admitted | Failure | Overdrawn | Merged | Outcome | Tag |
| --- | --- | --- | --- | --- | --- |
| no | any | any | any | `NotRun` | 0 |
| yes | `Certificate` | any | any | `CertificateOverrun` | 8 |
| yes | `FiringExhausted` | any | any | `FiringExhausted` | 9 |
| yes | `SignedLimit` | any | any | `Exhausted` | 3 |
| yes | `User` | any | any | `UserFailure` | 2 |
| yes | none | yes | any | `Overdrawn` | 6 |
| yes | none | no | yes | `Completed` | 1 |
| yes | none | no | no | `Conflicted` | 5 |

A void record gives each envelope the outcome `Voided`, tag 7. The decoder
refuses tag 4 and every tag above 9. A certificate overrun charges nothing,
because the estimate was wrong, not the client (DR-113).

## The merge and the cumulative outflows (item 11)

The merge keeps the runs in block order (`merge` in `executor.rs`). It admits
the owner draws and the moves of each run cumulatively, over all outflows of
each wallet (r28:650, r28:1046). This rule replaces Greg's rule of one native
payer for each wallet (decision 45, superseded at F:594). The model
`WalletOutflowAdmission` shows that the one-payer rule lets a block overdraw
a wallet.

```text
⟨Merge the runs⟩ ≡
function MERGE(R, effects, admitted, outflows)
    footprints ← the footprint of each admitted run that did not fail
    room ← OUTFLOW_ROOM(outflows, BLOCK_OWNER_DRAWS(effects, admitted))
    candidates ← []
    for i in block order
        if not admitted[i], or effects[i] failed, or effects[i] is overdrawn: skip i
        if footprints[i] conflicts with a candidate: skip i
        if room.ADMIT(GROSS_MOVES(effects[i].journal)): add i to candidates
        else: unfit[i] ← true
    close_room ← room.CLOSE_ROOM()            ▹ the close holds of item 17
    (mid_root, merged) ← MERGE_RUNS(R, candidates)
    overdrawn[i] ← effects[i].overdrawn or unfit[i]
    return mid_root, merged, overdrawn and close_room
```

Let $`v`$ be the key of one wallet and token kind (`wallet_channel_id_of`).
The free amount of a REV key is $`\mathit{free}(W)`$. The free amount of
another token kind is its balance at $`R`$. `block_owner_draws` sums the
owner draws $`D(v)`$ of every admitted run, except a run with a certificate
overrun. The room of $`v`$ starts at $`\mathit{free}(v) - D(v)`$. The merge
fails the block when $`D(v)`$ passes $`\mathit{free}(v)`$.

`OutflowRoom::admit` takes the gross moves of one run out of each wallet,
$`g_{i}(v)`$, all or nothing. A run whose moves fit takes them from the room.
A run whose moves do not fit is unfit, and its outcome is `Overdrawn`. So for
each key $`v`$ and each set $`K`$ of kept runs,

```math
D(v) + \sum_{i \in K} g_{i}(v) \;\le\; \mathit{free}(v).
```

`close_room` gives the room that stays on each REV wallet. The close holds
start from it ([close holds](protocol-6-close.md#close-holds-item-17)). The
test `moves_and_draws_never_overdraw_a_wallet` checks this rule.

## Settlement (item 3)

Settlement pays for each admitted envelope at its signed price $`p`$
(`charges` in `settle.rs`). It uses the outcome of the envelope:

| Outcome | Rows | Charge of the payer $`w`$ |
| --- | --- | --- |
| `Completed`, `Conflicted` | `used_rows` | The usage of the run: $`p \cdot c_{w}`$ for COMMs and $`p \cdot b_{w}`$ for bytes. |
| `UserFailure`, `Exhausted`, `Overdrawn`, `FiringExhausted` | `committed_rows` | The commitment $`\mathit{need}_{w}`$ (Lemma 2). |
| `CertificateOverrun`, `NotRun`, `Voided` | none | Nothing. |

Here $`c_{w}`$ and $`b_{w}`$ are the COMM phlo and the byte phlo that
`client_usage` gave to $`w`$. Settlement checks each charge against the
commitment of its wallet. A charge above the commitment fails the block. A
conflicting run keeps its charge (F:353).

Settlement also debits the owner draws of each charged run. The COMM REV of every
row and draw goes to the proposer (`proposer_credit`). The byte REV goes to
the compute wallet (`compute_credit`). Settlement burns nothing (F:343-355).
Amounts are 256-bit, as on `dev`, and the code checks every sum.

`settle_block` then applies the debits, the credits and the kept transfers of
the merged runs on the state after the merge. It refuses a settlement that
mints REV. It reads the held REV of every touched wallet before and after the
writes, and it fails the block when the totals differ. A settlement with no
write keeps the root of the merge.

```text
⟨Settle the block⟩ ≡
function SETTLE_BLOCK(mid_root, inputs, gate, runs, outcomes, journals, kept)
    settlement ← CHARGES(inputs, gate, runs, outcomes, proposer)
    settlement.transfers ← the journal entries of the kept runs
    before ← the held REV of each touched wallet at mid_root
    APPLY(settlement)                  ▹ debits, credits and transfers
    run the REV hook after settlement  ▹ only the no-op hook runs
    fail the block unless the held REV after equals before
    return settlement and the settled root
```

## Replay (item 16)

Replay checks a block record against a new execution of its runs
(`replay_record` in `executor.rs`):

```text
⟨Replay one block record⟩ ≡
function REPLAY_RECORD(record, block, prior)
    check that the record names the block
    predicted ← VOID_BEFORE_RUNS(block)
    if the record is void for the predicted reason: compare it with the void record and stop
    differ if the record is void for another reason (b) or (c), or if the block is void
    differ if the envelopes or their order differ from the record
    replayed ← REPLAY_HELD(R, the recorded entries, the recorded gate, prior)
    differ unless the entries, the mid root and the settlement equal the record
    replay the close under the recorded close order
    differ unless the post root, the close phlo (0 for a (d) record) and the close
        firings equal the record
```

`replay_held` first checks the recorded gate (`check_recorded`). It runs the
gate again at $`R`$ and compares each entry with the record. So the plans of
replay equal the plans of play. `replay_one` then replays each admitted
envelope with `meter::replay`:

```text
⟨Replay one envelope⟩ ≡
function REPLAY(recorded, plan, policy)
    controls ← decode the signed controls, and check them against plan.Δ
    differ if the recorded bound source differs from plan.bound_source
    (recording, journal) ← decode the evidence. Each part must name the envelope
    T ← the owner table of the record                ▹ no store read
    binding ← the binding of T, with the pre-state source and a read log
    differ unless the recorded user log has one event for each event of the journal
    folded ← FOLD_JOURNAL(contract, recording, journal, binding)   ▹ before the evaluation
    trace ← the recorded trace of the journal
    evaluation ← EVALUATE in a native replay environment at R that follows trace
    metered ← ⟨Measure one run⟩ from evaluation and folded
    VERIFY_READS(the read log, T)       ▹ each read entry against the pre-state
    OWNER_END_CHECK(the consulted purses, T)
    differ if metered.byte_phlo or the failure differs from the record
    if metered.failure ≠ ⊥: restore the checkpoint   ▹ a failed run writes nothing
```

`verify_reads` checks each entry that replay read against its budget and its
funded byte at $`R`$. `owner_end_check` rejects a replay that consulted an
unlisted purse while the table had room. So a producer cannot omit a purse
from the table to change the budget of a run. The cells of the REV natives
come from the native replay session
([replay of the native cells](protocol-6-native-rev-cells.md#replay-of-the-native-cells-item-24)).

## Faults and differences (item 15)

Under order-then-execute, an evaluation failure is an outcome of its run,
never an error that stops the block (F:413). Every node executes the same
ordered block. So an error at that block stops every node.

| Failure | Class | Effect |
| --- | --- | --- |
| `RSpaceError` `HistoryError`, `RadixTreeError` or `KvStoreError`, and `InterpreterError` `IoError` | Node fault | `Err`, and the engine retries the block. |
| Any other platform failure, or an unclassified failure | `User` | `UserFailure`. The run pays its commitment (F:352, decision 136). |
| An evaluation error | `User` | An outcome, as `dev` records it in `ProcessedDeploy`. |
| A failed read of the pre-state funding (`PreStateFundingRead`) | Availability | `Err` in play, and `Fault` in replay. |
| An allocation failure while the node decodes the signed controls | Node fault | `Err`, never `InvalidTerms` (round 3, F11). |

`ReplayFailureV6::classify` in
[`backend.rs`](../../../../casper/src/rust/v6/backend.rs) splits each failure
of replay. A failure is a `Fault` exactly when `CasperError::is_availability`
holds for it. That is the case for `BlockNotHeld`, a missing root
(`RootNotFound`) and `PreStateFundingRead`. The engine retries a fault, and a
fault is not evidence. Every other failure is `Differs`, the only evidence
against the block.

## The block record (items 4 and 16)

`BlockRecord` in
[`block_record.rs`](../../../../casper/src/rust/v6/block_record.rs) holds
one entry for each envelope, keyed by its `DeployIdV6`. An entry holds the
outcome, the user log, the COMM phlo, the footprint, the stored-byte phlo, the
evidence and the bound source. The block record holds the roots, the gate,
the settlement, the void reason, the close phlo, the close firings and the
close order. The layout of each field is in
[The recording format of a protocol-6 run](protocol-6-recording-format.md#the-block-record).

| Void reason | Tag | When | Record |
| --- | --- | --- | --- |
| (b) `SlashRecords` | 2 | The block carries slash records. | Post root $`R`$, every entry `Voided`, no system deploy. |
| (c) `UnreadableTerms` | 3 | The envelopes or the gate inputs do not decode. | As for (b). |
| (d) `CloseFailed` | 4 | A deploy of the close failed with a traced failure. | Post root $`R`$, the entries of the runs, one failed system deploy. |

Tag 1, the uncovered close (a), stays reserved for step B6 (decision 119), and
the decoder refuses it. A void record records no close cost. The block is void, not rejected (F:413).

The report of a block, the gRPC event of a block hash, replays the record of
a protocol-6 block (`trace_v6` in
[`reporting_casper.rs`](../../../../casper/src/rust/reporting_casper.rs),
item 29). The engine replays each run with the reporting logger of its body
entry and compares the runs with the record. The system deploys of the close
then replay on a reporting runtime with the gate of the close. The engine
checks the close as consensus replay does. A record that is void before its
runs reports its entries without events.

The report takes no consensus permit and saves no mergeable channels. Each
deploy carries the receipt of its record entry. The receipt holds the
outcome, the COMM phlo, the phlo of the stored bytes (field `compute_phlo`)
and the event count. The test `a_protocol_6_block_reports_the_receipt_of_its_record` checks
that the post-state of the report is the post root of the record. It also
checks the events of the user run and the receipt of the entry.

## Record size and calibration (items 30 and 31)

The demand cap bounds the sum of the signed limits of the envelopes in a
block. The proposer and the validity check both apply it. Its default comes
from the byte budget of the block record.

Let $`B_{\mathit{rec}}`$ be the
bytes of the record (`DEFAULT_BLOCK_RECORD_BYTES`) and $`N_{\max}`$ the most
envelopes in a block (`DEFAULT_MAX_ENVELOPES`). Let $`r_{0}`$ be the overhead
of an entry and $`b_{0}`$ the overhead of a block. Let $`\lambda`$ be the log
bytes for each phlo, in thousandths. Then

```math
\mathit{cap} = \Bigl\lfloor \frac{1000 \cdot (B_{\mathit{rec}} - N_{\max} \cdot r_{0} - b_{0})}{\lambda} \Bigr\rfloor .
```

The record cites the cap 5,845,811 phlo for the fixtures of item 30 (O-8).
The defaults are $`B_{\mathit{rec}} = 8388608`$, $`N_{\max} = 256`$,
$`r_{0} = 4096`$ (`DEFAULT_ENTRY_OVERHEAD_BYTES`), $`b_{0} = 32768`$
(`DEFAULT_BLOCK_OVERHEAD_BYTES`) and $`\lambda = 1250`$
(`DEFAULT_LOG_MILLIBYTES_PER_PHLO`), so the cap is 5,845,811. The
calibration of 2026-11-30 (O-3) changes none of these values. It sets the
limit of each test fixture to the measured cost of its run. It also sets the
pins of [the close bound](protocol-6-close.md#the-close-meter-and-the-close-phlo-item-16)
again. Four open defects hold some fixture limits, and these limits stay
until a measurement of the fixed code (DR-139, Verification).

*Amended on 2026-11-30 (R-17, [DR-141](../cost-accounting-decision-records.md#dr-141--the-run-bound-and-the-firing-bound-count-each-region-once-r-17)).*
R-17 is fixed, and the five tests that it held sign the measured work of
their runs. Three open defects (R-18, R-19 and R-21) still hold fixture
limits.

The record names one gap of record size and does not close it (K16). The
record size of an entry is not bounded by its allowance. Owner work is
outside the client's bound, and some evidence bytes are bounded by no phlo.
The records of the close have no byte bound either. The user ruled on
2026-11-25 that K16 is not for the merge and that a note of it is permitted.

## Parts that still change

One point of step 5 can still change this page:

| Subject | Open point | Where |
| --- | --- | --- |
| The fixture limits that three open defects hold (item 30) | The limits stay until a measurement of the fixed code. | [Record size and calibration](#record-size-and-calibration-items-30-and-31) |

*Amended on 2026-11-30.* The same-signer verdict settles the same-signer case
of held reducers (item 14). It is the rule of the paper (F:305), and a test
and a model check it ([received data](#received-data-runs-under-the-continuations-membrane-f305)). R-17 is
fixed ([DR-141](../cost-accounting-decision-records.md#dr-141--the-run-bound-and-the-firing-bound-count-each-region-once-r-17)),
so three open defects hold fixture limits, not four. Before, the page listed
two points: the same-signer case, which item 14 did not state and which no
test checked, and the fixture limits that four open defects hold.

*Amended on 2026-12-01 (DR-146).* DR-146 makes the same-signer case the rule
for each received process. The link above points to the section that
replaces the section on held reducers.

## Known gaps and residuals (item 31)

The merge records these points and does not close them:

- Record size (K16), as the section above states.
- Residual R1 of DR-129: a dishonest producer can claim `Stored` on a guarded continuation, as `dev` allows.
- The same producer can also name a limit event at a met limit, after the ruling on COMM-source guards of 2026-11-28.
- That power is narrower than the first one. It stops a run instead of suppressing a COMM, and the bound check stays exact.
- A join that names one channel more than once has a residual. No deploy reaches such a join (`ReceiveOnSameChannelsError`).
- The history reader of `dev` panics on an I/O error. Inside an evaluation, the panic becomes a recorded unclassified failure.

## Differences from Greg's code

- The merge does not adopt Greg's compute charge, which the cost schedule of `dev` prices (item 6). Entry tag 6 stays unused.
- The merge does not adopt surface metering. Greg's surface tags 18 and 19 of an entry stay unused.
- The cumulative outflow admission replaces Greg's one native payer for each wallet (item 11).
- The merge does not adopt Greg's pooled replay runtime. Replay follows the recorded decisions in native replay (item 24).
- The paper charges an error found before execution its parsing cost (F:352). The code charges a refusal nothing (item 28).

## Consequences

- A run that crosses an evidence limit is a recorded `UserFailure` that pays its commitment (item 21). Before, the engine retried the block.
- A failed run pays its commitment, and a conflicting run pays its usage. A certificate overrun pays nothing.
- No run sees the effects of another run of its block. The gate, the budgets and the funded bits read only $`R`$.
- The gate refuses a compound offer that the joint wallet funds as `InvalidTerms`, with zero charge. The CLI signs for the components.
- In a compound deployment, an unsealed top level opens a region of the payer of the running deployment (decision 51).

## Verification

The [Verification section of DR-139](../cost-accounting-decision-records.md#dr-139--the-ca-canary-merge-of-2026-11-25-runs-gregs-protocol-6-pipeline-with-the-branchs-cost-accounting)
lists every model, proof and test with its result. In short:

| Part | Model or proof | Tests |
| --- | --- | --- |
| Gate, payers and exact intents (items 2, 22 and 28) | [`FirstComeGate.tla`](../../../../formal/tlaplus/cost_accounted_rho/FirstComeGate.tla) and [`FirstComeGate.v`](../../../../formal/rocq/cost_accounted_rho/theories/FirstComeGate.v) | The 26 tests of [`gate_spec.rs`](../../../../casper/tests/v6/gate_spec.rs), `the_gate_ignores_balances_moved_by_earlier_runs` |
| Owner budgets (F:368) | [`OwnerShare.tla`](../../../../formal/tlaplus/cost_accounted_rho/OwnerShare.tla) and [`OwnerShare.v`](../../../../formal/rocq/cost_accounted_rho/theories/OwnerShare.v) | `n_budgets_never_pass_the_free_amount`, `the_owner_share_is_fixed_at_the_pre_state`, `owners_never_draw_more_than_their_free_share` |
| Cumulative outflows (items 11, 17 and 22) | [`WalletOutflowAdmission.tla`](../../../../formal/tlaplus/cost_accounted_rho/WalletOutflowAdmission.tla) and [`WalletOutflowAdmission.v`](../../../../formal/rocq/cost_accounted_rho/theories/WalletOutflowAdmission.v) | `moves_and_draws_never_overdraw_a_wallet` |
| Record and replay (item 16) | [`RecordReplay.tla`](../../../../formal/tlaplus/cost_accounted_rho/RecordReplay.tla) and [`RecordReplay.v`](../../../../formal/rocq/cost_accounted_rho/theories/RecordReplay.v) | `entries_are_keyed_by_deploy_id_v6`, `a_two_envelope_record_keys_each_entry_by_deploy_id_and_replays` |
| Faults and differences (item 15) | [`RetryOrVerdict.tla`](../../../../formal/tlaplus/cost_accounted_rho/RetryOrVerdict.tla) and [`RetryOrVerdict.v`](../../../../formal/rocq/cost_accounted_rho/theories/RetryOrVerdict.v) | `a_missing_pre_state_root_in_replay_is_a_fault`, `a_differing_record_in_replay_differs`, `a_failed_funding_read_is_a_fault` |
| Settlement (item 3) | [`NativeSettlementU256.tla`](../../../../formal/tlaplus/cost_accounted_rho/NativeSettlementU256.tla) and [`NativeSettlementU256.v`](../../../../formal/rocq/cost_accounted_rho/theories/NativeSettlementU256.v) | `a_failed_run_pays_each_wallet_its_commitment`, `the_byte_rev_reaches_the_compute_wallet`, `owner_draws_are_credited_once_per_component` |
| Failure classes (DR-113) | Unit tests of `run_failure` and `outcome` | `a_lane_over_its_certified_bound_is_a_certificate_overrun_and_is_not_charged`, `a_bound_denial_takes_the_class_of_the_bound_source` |
| Attribution of a COMM row (item 14, decisions 1 to 8) | [`CommRowAttribution.tla`](../../../../formal/tlaplus/cost_accounted_rho/CommRowAttribution.tla), [`CommRowAttribution.v`](../../../../formal/rocq/cost_accounted_rho/theories/CommRowAttribution.v), [`NativeOwnerRefusal.tla`](../../../../formal/tlaplus/cost_accounted_rho/NativeOwnerRefusal.tla) and [`SystemResidueSeal.v`](../../../../formal/rocq/cost_accounted_rho/theories/SystemResidueSeal.v) | `a_peeked_datum_pays_its_writer_one_cell_and_the_client_the_bytes`, `a_stored_continuation_pays_the_bytes_and_the_clients_send_one_cell`, `a_send_and_a_receive_of_one_run_are_one_region`, `the_item_test_admits_a_data_owner_that_covers_only_its_cell` and `occurrences_and_indexed_occurrences_apply_one_mask`. Part (k) of item 14 lists the others. |

The TLA+ models rest on the temporal logic of actions
([doi:10.1145/177492.177726](https://doi.org/10.1145/177492.177726)). TLC
checks each model with a failing configuration for each safety property
(item 12). The Rocq proofs are closed under the global context. On
2026-11-28, [`meter_block_spec.rs`](../../../../casper/tests/v6/meter_block_spec.rs)
passed 25 of 25 tests and
[`owner_budget_spec.rs`](../../../../casper/tests/v6/owner_budget_spec.rs)
16 of 16.

## Code map

| Part | File | Main functions |
| --- | --- | --- |
| Block pipeline, merge and replay | [`executor.rs`](../../../../casper/src/rust/v6/executor.rs) | `execute_prior`, `execute_held`, `merge`, `finish`, `replay_record`, `replay_held`, `replay_one` |
| Gate | [`gate.rs`](../../../../casper/src/rust/v6/gate.rs) | `gate_block`, `check_recorded`, `paying_wallets`, `resolve_joint_wallets` |
| Meter, demand, plan and budgets | [`meter.rs`](../../../../casper/src/rust/v6/meter.rs) | `classify`, `plan`, `play`, `replay`, `client_usage`, `lane_overrun`, `run_failure`, `outcome` |
| Settlement | [`settle.rs`](../../../../casper/src/rust/v6/settle.rs) | `charges`, `used_rows`, `committed_rows`, `settle_block` |
| Record | [`block_record.rs`](../../../../casper/src/rust/v6/block_record.rs) | `BlockRecord`, `EnvelopeOutcome` |
| Replay classes | [`backend.rs`](../../../../casper/src/rust/v6/backend.rs) | `ReplayFailureV6::classify` |
| Demand cap | [`resource_policy.rs`](../../../../casper/src/rust/v6/resource_policy.rs) | `DEFAULT_DEMAND_CAP`, `ShardResourcePolicy` |
| COMM row attribution (item 14) | [`observation_construction.rs`](../../../../rholang/src/rust/interpreter/accounting/observation_construction.rs) | `comm_authority`, `collapse_own_origin`, `continuation_pays`, `data_only_positions` |
| Identity (i) and the rekey | [`authority.rs`](../../../../rholang/src/rust/interpreter/accounting/authority.rs) | `origin_cost_region`, `has_origin_identity`, `rekey`, `rekeyed_key` |
| Rule (ii) | [`owner_funding.rs`](../../../../rholang/src/rust/interpreter/accounting/owner_funding.rs) | `opens_origin_regions`, `signed_region`, `fired_body_context`, `seal_is_own_origin` |
| One filter for every reader | [`regions.rs`](../../../../rholang/src/rust/interpreter/accounting/native_phlo_rules/measurements/regions.rs) | `pays`, `occurrences`, `indexed_occurrences`, `region_demands_filtered` |
| Production limits and the recording codec | [`production_limits.rs`](../../../../casper/src/rust/util/rholang/costacc/production_limits.rs) and [`offered_evidence.rs`](../../../../casper/src/rust/util/rholang/costacc/offered_evidence.rs) | `offered_funded_v6_replay_limits`, `encode_measured_runtime_recording`, `native_user_event_count` |
| Block report | [`reporting_casper.rs`](../../../../casper/src/rust/reporting_casper.rs) | `trace_v6` |

## References

The F1R3Lang cost-accounting paper and the stall-loop design are in another
repository:

| Field | Value |
| --- | --- |
| Repository | `F1R3FLY-io/publications` |
| Revision | `003fd75d8` (2026-11-06) |
| Paper path | `cost-accounting/f1r3lang-cost-accounting/f1r3lang-cost-accounting.tex` |
| Paper URL | <https://github.com/F1R3FLY-io/publications/blob/main/cost-accounting/f1r3lang-cost-accounting/f1r3lang-cost-accounting.tex> |
| Lines of the paper that this page cites | 204, 220, 241, 249, 254, 256, 264, 265, 267, 281, 288, 296, 297, 305, 325, 337 to 355, 367, 368, 413, 530, 531, 594 and 595 |
| Design path | `cost-accounting/stall-loop-design/stall-loop-design-r28.tex` |
| Lines of the design that this page cites | 95, 628, 643, 646, 650 and 1046 |

1. Knuth DE. Literate programming. *The Computer Journal* 27(2):97-111,
   1984. [doi:10.1093/comjnl/27.2.97](https://doi.org/10.1093/comjnl/27.2.97).
2. Lamport L. The temporal logic of actions. *ACM Transactions on
   Programming Languages and Systems* 16(3):872-923, 1994.
   [doi:10.1145/177492.177726](https://doi.org/10.1145/177492.177726).
3. Saarinen M-J (editor), Aumasson J-P. The BLAKE2 cryptographic hash
   and message authentication code (MAC). RFC 7693, 2015.
   [doi:10.17487/RFC7693](https://doi.org/10.17487/RFC7693).
