# Protocol 7 execution APIs and state recovery

## Status and purpose

This document explains five implemented repairs on
`ca/fix-execution-api-and-restore`. The first implementation is commit
`724a3fad9c6f8843279483335057684da49743cb`, based on merged `ca-canary`
`4ae48140c34a417d7925ed1b8deb5135fadf9ec1`. Merge `528766daf` adds `ca-canary`
`5f7b930c1`. The review changes that follow it take protocol 7 transfer summaries
from the execution record and retry live reports that wait for execution
(section 2). The [commit table](#compatibility-and-verification-limits) lists
them. The repairs have local verification; they are not yet merged into
`ca-canary`. This document describes the implementation and its limits. It does
not establish a new protocol decision.

The repairs make existing execution data available to readers and allow a node
to recover the state required by protocol 7. The five groups are:

| Change | Failure it corrects | Result |
| --- | --- | --- |
| 1. Protocol-aware exploratory reads | A public query of stored code loses the origin information required by the seal checks. | The query preserves stored origins and leaves the selected state unchanged. |
| 2. Canonical reports and native transfer summaries | Reports refuse protocol 7, while the old summary decoder expects the legacy vault interface. | Reports replay the canonical execution record; summaries list the record's settled REV movements and the refused native transfer calls. |
| 3. Late-validator restore | Startup treats the approved block as genesis and tries legacy replay against ordered execution. | Startup imports the executor checkpoint from the bootstrap, checks it against the approved attestation, and needs only the retained block window. |
| 4. Missing-state classification | A temporarily absent attested root becomes an invalid-transaction verdict. | A checked, consistent attestation can use the existing bounded state-fetch and retry path. |
| 5. Bootstrap response routing | The genesis ceremony discards the response channel needed by runtime state recovery. | The running bootstrap forwards responses to the existing requester. |

The [verification record](../cbc-evidence/protocol-7-execution-repairs.md) contains
test totals and historical results. The [correctness claim](../claims/protocol-7-execution-boundaries.md)
and [formal package](../../formal/rocq/protocol7/README.md) state the narrower
properties covered by the models and proofs.

## Concepts needed for the examples

An **exploratory read** evaluates a query against a selected stored state without
committing its effects. A **stored origin** records the authority associated with
stored code. Protocol 7 seals use that information when the code executes.
Keeping the information does not give a caller the stored owner's signing key.

Protocol 7 separates **ordering** a block from **executing** it. An ordered block
can attest to an earlier executed block. An **attestation** identifies that block
and its state root. A **state root** is the hash that identifies a tuple-space
snapshot. An **execution record** describes the canonical execution, including
its input root, output root, outcomes, and accounting results.

The **last finalized block (LFB)** and the **order floor** constrain consensus
history. They are distinct from the execution checkpoint. Restoring execution to
an earlier attested checkpoint must not move those consensus floors backward.
The existing `v6` Rust module names also contain the protocol 7 implementation.

A **COMM** is a tuple-space communication event that matches a send and a receive.
Reports group events by execution phase. **USER** identifies user execution;
system phases and accounting settlement are separate. A **void block** has its
user effects rolled back even if an individual operation ran before the failure.

## Running the minimum viable examples

The minimum viable examples (MVEs) below are regression tests with their smallest
useful input and expected result explained inline. They use temporary stores and
test keys. They do not require a deployed network, Docker, or production keys.
Use the implementation revision above, or a descendant that retains these tests.

Install the build dependencies in the [developer guide](../../DEVELOPER.md).
The commands use Bash, Rustup, Cargo, and the repository's pinned toolchain.
The recorded runs used Linux on AMD64. From the repository root, run:

```bash
export RUSTFLAGS='-C target-feature=+aes,+sse2'
export CARGO_BUILD_JOBS=4
export RUST_BACKTRACE=1
export REPAIR_TEST_LOG_DIR="${TMPDIR:-/tmp}/protocol7-repair-tests"
mkdir -p "$REPAIR_TEST_LOG_DIR"
set -o pipefail

run_regression() {
    local crate="$1" target="$2" filter="$3"
    local target_args=(--lib)
    if [[ "$target" != lib ]]; then
        target_args=(--test "$target")
    fi
    scripts/ci/run-tests.sh cargo test --locked -p "$crate" \
        "${target_args[@]}" "$filter" -- --test-threads=4 \
        2>&1 | tee "$REPAIR_TEST_LOG_DIR/$filter.log"
}
```

Keep that Bash session for the commands below. The wrapper takes the shared test
lock. It can wait for another local Rust test run. A filter must select at least
one test; a result with zero selected tests does not verify the repair. These
examples use default Cargo features.

## 1. Preserve stored origins in exploratory reads

### Failure and cause

A shallow getter could work while a getter that created and consumed a nested
continuation failed with an error containing `outside the origin`. The contract
had been stored under protocol 7, but the exploratory runtime did not retain its
seal records. The failure was in the evaluation context supplied by the reader.
It did not show that the contract needed a funded caller or a different signature.

### Correction and rationale

The [block API](../../casper/src/rust/api/block_api.rs) supplies the selected
block's protocol to
[`RuntimeManager::play_exploratory_deploy_for_protocol`](../../casper/src/rust/util/rholang/runtime_manager.rs).
For protocol 7, that method enables seal-record retention before evaluation.
The existing wrapper keeps protocol 1 behavior for its existing callers.

This reuses the interpreter's existing origin checks with the information they
need. It preserves the selected root, query cost limits, separate cost and gross
charge results, and isolation of query writes. It does not disable a seal check.

### MVE

The test installs this contract with origin retention enabled:

```rholang
contract @"sealed-query"(@depth, ret) = {
    if (depth == 0) { ret!("ok") } else {
        new state in {
            state!(depth - 1) |
            for (@next <- state) { @"sealed-query"!(next, *ret) }
        }
    }
}
```

It then evaluates this separate exploratory query against the saved checkpoint:

```rholang
new ret in {
    @"sealed-query"!(1, *ret) | @"query-write"!(1)
}
```

The expected result is `"ok"`. Reading `"query-write"` from the original
checkpoint must still return no data. The test repeats the query at depths
0, 1, 8, and 24. As a negative control, it evaluates the depth-1 query with the
protocol-1 configuration against the same protocol-7 state and checks the
`outside the origin` error. That control recreates the mismatched configuration;
it does not assert that normal protocol-1 contracts are broken.

```bash
run_regression casper mod exploratory_deploy_preserves_nested_stored_origins_without_committing
```

The complete fixture and assertions are in the
[runtime manager tests](../../casper/tests/util/rholang/runtime_manager_test.rs).
This example proves the nested query works without committing its writes. It
does not prove that every possible public contract is a valid exploratory query.

## 2. Report canonical execution and decode native transfers

### Failure and cause

The report API explicitly refused non-genesis protocol-7 blocks. Removing that
refusal alone would have selected legacy replay and the wrong execution context:
the root attested in an ordered block can describe earlier execution. It need
not be the result of executing that block's own deployments.

There was a second mismatch at the API boundary. The legacy transfer summary
decoder expected the old vault transfer channel and arguments. Protocol 7 calls
the native `rho:rev:wallet` interface with a method, an argument tuple, and a return
channel. A transfer could update balances while the old decoder produced no
usable transaction summary.

### Correction and rationale

The [report API](../../casper/src/rust/api/block_report_api.rs) obtains the target
block's canonical record and historical prior-deploy context from
[`V6Engine::report_context`](../../casper/src/rust/v6/engine.rs).
[`BlockExecutor::report`](../../casper/src/rust/v6/executor.rs) captures events
through `ReportingRspace` while using the existing checked `replay_after` path.
The result must match the record's output root, outcomes, and settlement.

Historical prior-deploy context includes only dispositions earlier than the
target's canonical position and within the existing deploy lifespan. Using
today's complete disposition table could incorrectly label a historical deploy
as a duplicate of itself or of a later occurrence.

The reporting runtime starts at the record's explicit input root and uses the
reporting replay permit. It retains the existing file-service bindings. User and
system events remain separate. Empty user phases retain a marker. Failed,
conflicting, unexecuted, and void outcomes cannot appear as successful deploys.
When canonical execution is not available, the HTTP report route returns 503.

A block's execution record becomes available only after a later finalized block
cites it, so a live report attempted at finalization finds no record. The
[runtime setup](../../node/src/rust/runtime/setup.rs) then starts report
recovery, for each report error that recovery treats as retryable
(`BlockReportError::is_retryable`). Recovery tries again at increasing intervals,
up to one minute, until the record is available, and then publishes the
`transfers-available` event.

The [transfer summary](../../node/src/rust/web/block_info_enricher/canary.rs) of
a protocol 7 block other than genesis comes from the block's execution record.
[`TransferSummaries`](../../node/src/rust/web/block_info_enricher.rs) selects the
source with the report path's rule, so protocol 1 blocks and genesis keep the
existing report decoder. The record's settlement lists each REV movement of a
completed deploy, in journal order, with the deploy's envelope signature, the
source, the recipient, and the exact amount. The executor journals these
movements during proposal and replay, so every node that fixes the record has
the same list. The summary keys each movement by the deploy signature, so every
deploy in a successful report receives a list. A deploy that failed, or whose
effects the block discarded, settles nothing, so its list has no settled entries.

Report events add only refused `transfer` calls: a wallet COMM whose response on
its return channel is `(false, reason)`. A `true` response, an unanswered call,
or an ambiguous correlation adds nothing, because the record already lists each
settled movement. Deploy code that sends `(true, …)` on its own return channel
therefore cannot add a settled movement.

An earlier version of this adapter decoded every transfer from report events.
A recipient that failed to parse, or two calls that shared one return channel,
made the summary of the whole deploy unavailable. The HTTP API then returned
`null` for that deploy after a successful report, but the
[API reference](../node/api-reference.md#transfer-behavior) uses `null` only for
node reasons. Movements by wallet operations other than `transfer`, such as
`fundGrant`, were also absent. The execution record has neither limitation.

Address owners remain base58 addresses. Other native owners, such as custody
names, grants, and processes, use `wallet:<hex>` with the canonical
wallet-channel hash. This prevents a custody identity from being presented as an
address wallet. The adapter reuses the existing owner decoder; it does not change
native transfer execution.

### MVE: a successful and a rejected call

The integration test creates temporary Alice and Bob keys and funds Alice with
100000 units. The native call has this shape; `bob_address` below denotes the
address generated by the fixture, and is not a literal deployment parameter:

```text
wallet!("transfer", (Alice's deployer ID, bob_address, 600), "out")
"out"!((true, result))
```

The first canonical report must retain Alice, Bob, amount 600, and the response
`true`. A later request for 1000000 units must retain the response `false`.
The Rholang deploy can complete normally while its requested wallet transfer
returns failure; those are different outcomes. The test reports each block twice
and checks that reporting does not change the recorded balance. It also checks
a response consumed by a continuation in a later block.

```bash
run_regression casper mod canonical_reports_preserve_native_calls_results_and_delayed_continuations
run_regression casper mod a_protocol_7_block_without_canonical_execution_is_refused_without_legacy_replay
```

See the [native report fixture](../../casper/tests/v6/conservation_spec.rs) and
[API unavailable-execution test](../../casper/tests/api/block_report_api_test.rs).

### MVE: exact amounts, refusals, and incomplete traces

The summary unit fixture builds a settlement and a report for one deploy. A
settled movement of `18446744073709551615` units, the largest `u64`, must appear
as that exact string. A refused call for `9007199254740993` units, one above the
largest consecutive integer exactly representable by a JavaScript `Number`, must
appear as `"9007199254740993"`, with `success` set to `false` and the reason in
`failReason`. The fixture covers a custody recipient, a grant recipient, and a
movement back from a grant share. A movement of another token kind must not
appear.

A `(true, …)` response must add no entry, even when it is followed by a
`(false, …)` response on the same channel. An unanswered call, two calls that
share one return channel, and a call whose recipient does not parse must each
keep the settled movements and add nothing. A refusal in a later USER segment
remains valid. Marking the whole deploy failed, or moving the trace to a system
phase, must add no entry. A property test generates settlements and event
streams. It checks that the settled entries equal the record's REV movements in
order, and that report events add only entries with `success` set to `false`.

A second unit test gives the live report handler a report error that recovery
retries. The handler must request report recovery and must not mark the block
as reported.

```bash
run_regression node lib rust::web::block_info_enricher::canary::tests
run_regression node lib a_retryable_live_report_failure_requests_recovery
run_regression casper mod a_block_record_replays_and_a_tampered_one_does_not
run_regression casper mod a_firing_set_off_by_the_close_over_its_bound_fails_the_close_and_the_void_record_replays
```

These tests cover the summary sources, the retry trigger, checked record replay,
and whole-block rollback. They do not permit a report event to add a settled
movement.

## 3. Restore execution without moving the LFB

### Failure and cause

A joining node downloads an approved block and state. The old startup path
treated that approved block as the executor's genesis anchor. It also used the
legacy mergeable-channel replay path. On protocol 7, the approved block may
attest to an earlier executed block, and downloaded tuple-space state does not
contain all canonical executor metadata. Legacy replay failed with errors such
as `SystemRuntimeError(ConsumeFailed)`. Skipping that replay alone would still
leave the executor anchored to the wrong block.

### Correction and rationale

An earlier revision of this repair rebuilt the executor metadata from genesis.
Peers delete old block bodies by default, so a joining node asked for blocks
that no peer held. A new validator then repeated its requests without end, and a
validator that was down for some minutes could not return. The current repair
imports the executor checkpoint instead.

[Initialization](../../casper/src/rust/engine/initializing.rs) requests the same
bounded block window for protocol 7 as for protocol 1. The window starts at the
sum of the maximum parent depth, the depth buffer, and the deploy lifespan below
the approved block. With the default values, that is 325 blocks. Peers keep at
least this window.

The approved block attests to an earlier executed block, the **checkpoint**. The
node already downloads the checkpoint's state root. The bootstrap also sends one
**execution entry** for each held block, in the `executions` field of the
existing `FloorCacheResponse` message. An entry holds the block's canonical
position, its state root, and the hash of its **citer**, which is the ordered
block that carries its execution record. An entry with an empty citer states that
the bootstrap holds the block but has no cited execution for it.

[The import](../../casper/src/rust/v6/checkpoint.rs) reads each record from the
citer's body in the local block store. It uses only blocks in the history of the
approved block, up to the position of the checkpoint. It refuses the import
unless all of these conditions hold:

1. The bootstrap answered for each block, and no two executed blocks share a position.
2. The root of the checkpoint equals the root that the approved block attests.
3. The citer carries a record for the block with the stated output root.
4. When two positions are adjacent, the output root of the first is the input root of the second.
5. Each held ancestor of an executed block is also executed.
6. No entry disagrees with an execution that this node already stores.
7. The held blocks reach each height at which a deploy that is not yet executed could already have run.

Condition 7 protects the rule that a deploy runs one time. For a deploy in a
block of height `n`, the earliest such height is
`max(valid_after_block_number, n - deploy_lifespan) + 1`.

One atomic write stores the positions, roots, citers, and recent deploy statuses.
A node that already stores the checkpoint does not import. A refusal gives a
specific error, and the existing restore retry requests a new approved block.

[Executor startup](../../casper/src/rust/v6/engine.rs) then compares the stored
root of the checkpoint with the attestation, as before. Normal engine processing
starts only after that check, through the existing
[Casper startup](../../casper/src/rust/casper.rs).

Startup also moves the order floor up to the approved block. A node that returns
after an outage keeps its old order floor. Without this step, its linearizer
starts from a block that is no longer connected to the held blocks, and execution
stops. The step never moves the floor down, so a normal restart is unchanged.

The earlier reconstruction remains as a fallback for a bootstrap that sends no
execution entries. It can succeed only when the window reaches genesis or the
node's own stored prefix. Its steps do not enter the live linearizer timer.

### MVE

The regression creates the following history with separate runtime stores for
the established node and the joining node. Bob starts at zero.

| Block | Deployments | Attestation in the block | Bob after that block executes |
| --- | --- | --- | --- |
| Genesis | Initial funding for Alice | Genesis state | 0 |
| First | Transfer 600 to Bob | Genesis state | 600 |
| Approved | Repeat the exact first deploy, then transfer another 100 | First block's execution root | 700, because the repeated deploy is excluded |

This regression covers the fallback, which executes the blocks again. At restore
time, the approved block is the LFB, but its attestation names the first block's
execution root. The correct restored balance is therefore **600**.
The executor must not mark the approved block executed at that earlier root.
After a later block supplies the next execution record, the balance becomes
**700**, not 1300. This checks both the checkpoint distinction and duplicate
suppression.

```mermaid
flowchart LR
    G["Actual genesis<br/>Bob = 0"] --> F["Execute First<br/>Bob = 600"]
    F --> C["Restore checkpoint<br/>Approved attests to First"]
    C --> A["Later execute Approved<br/>Bob = 700"]
    L["LFB = Approved<br/>Order floor preserved"] -. "independent floor" .-> C
    style G fill:#e3f2fd,stroke:#1565c0
    style F fill:#e8f5e9,stroke:#2e7d32
    style C fill:#fff3e0,stroke:#ef6c00
    style A fill:#e8f5e9,stroke:#2e7d32
    style L fill:#f3e5f5,stroke:#6a1b9a
```

```bash
run_regression casper mod late_restore_recovers_canonical_execution_and_priors_without_moving_the_lfb
```

The [complete restore test](../../casper/tests/v6/conservation_spec.rs) also checks
unchanged LFB and order floor, restart, historical report priors, refusal of a
wrong attested root, restart with a pruned genesis body and existing metadata,
and refusal of a fresh restore with missing genesis evidence.

### Checkpoint import tests

The [import tests](../../casper/tests/v6/conservation_spec.rs) use the same kind
of chain. An importing node and an executing node must store identical executor
rows. An import must exclude a deploy that already ran. Each failed condition
must refuse the import and write nothing.

The [network tests](../../casper/tests/engine/state_sync_v7_checkpoint_spec.rs)
use three validators that delete their early block bodies. A new node must join.
A node with an old prefix must return, validate new blocks, and propose a block
that the network accepts. Without the order floor step, the second test stops
with an order floor at height 18 and an LFB at height 49.

```bash
run_regression casper mod checkpoint_import
run_regression casper mod state_sync_v7_checkpoint_spec
```

### Trust and remaining limits

- **Trust in the bootstrap.** The node accepts the positions, the checkpoint root, and the recent deploy statuses from its bootstrap, subject to the checks above. It does not derive them again from genesis. Protocol 1 trusts its bootstrap in the same way.
- **Conservation audit.** A checkpoint does not carry the full wallet index. A node that imports with a gap below the window writes a marker, turns off its periodic conservation audits, and logs one warning. The audits feed only a metric and a log. Nodes with a full index continue to audit.
- **Bootstrap version.** A bootstrap without the `executions` field cannot serve a joining node after the chain passes the window. The restore ends with an explicit error. Upgrade the bootstrap first.
- **Distance to the checkpoint.** Condition 7 can refuse a valid bootstrap when two facts are true. The checkpoint is more than about 26 blocks below the approved block, and a deploy that is not yet executed was signed almost one deploy lifespan before its inclusion. In the three-validator test the distance was 13 to 15 blocks. The refusal protects against a repeated execution. A later approved block can remove it.

## 4. Retry a checked attestation whose state is temporarily absent

### Failure and cause

In a live run, block 55 was rejected for an unavailable state root and the same
block was accepted about six minutes later after state arrived. The availability
guard assumed that a node anchored at genesis could not legitimately lack a
required root. It turned `AwaitingState` into `BlockException`; the caller then
recorded `InvalidTransaction`.

That assumption does not hold for asynchronous protocol-7 execution. Receiving
a structurally valid attestation is not proof that this node already holds its
state. Temporary local absence is also not proof that the proposer is invalid.

### Correction and rationale

The [validation worker](../../casper/src/rust/blocks/ingest/validation_worker.rs)
permits the existing state-fetch and retry path only after protocol-7 structural
checks pass, when the missing root equals the attested root, and when any known
canonical execution root agrees. The block remains awaiting validation.
Fetching state does not grant a valid verdict.

This changes the error classification at a validation boundary. It preserves
the existing fetch bounds, retries, and deadlines. Unrelated missing roots,
conflicting canonical roots, storage errors, and legacy corruption checks keep
their separate handling.

### MVE

Let `R` be the attested execution root and `S` a different root. The unit tests
exercise this decision at a genesis anchor:

| Missing root | Known canonical root | Eligible for this state-fetch exception? |
| --- | --- | --- |
| `R` | Not yet known | Yes; retain `AwaitingState(R)` |
| `R` | `R` | Yes; retain `AwaitingState(R)` |
| `S` | Not yet known | No |
| `S` | `R` | No |
| `R` | `S` | No |

```bash
run_regression casper lib an_unavailable_attested_root_is_not_a_verdict_against_its_proposer
run_regression casper lib an_attestation_does_not_excuse_an_unrelated_or_conflicting_missing_root
run_regression casper lib only_a_node_with_a_hole_in_its_history_may_defer
```

The first two tests bind the root comparisons and classification. The third
retains the existing corruption guard. They do not prove peer availability or
promise that every fetch will succeed. The full block-ingest group also covers
bounded fetch/retry and storage failures.

## 5. Keep the state-response channel through the genesis ceremony

### Failure and cause

The bootstrap's genesis-ceremony transition passed `None` where the running
engine expected the optional state-response sender. An old assumption said a
genesis-rooted node would never need runtime state recovery. The preceding
failure demonstrates why that assumption is insufficient.

A live request was served at 15:19:16 UTC on 2026-12-07, but its fetch expired at
15:21:06 UTC. The running bootstrap discarded the response because its requester
channel was absent. Increasing the timeout could not deliver the discarded
message.

### Correction and rationale

[`CasperLaunchImpl`](../../casper/src/rust/engine/casper_launch.rs) clones its
existing `state_items_tx` sender into the genesis-ceremony startup task.
[`GenesisCeremonyMaster`](../../casper/src/rust/engine/genesis_ceremony_master.rs)
passes that sender into `Running`, as the other startup paths already do.
The fix uses the existing requester and network messages. It adds no new state
transfer protocol, timeout, or peer trust rule.

```mermaid
sequenceDiagram
    participant Requester as State requester
    participant Peer as Serving peer
    participant Running as Running bootstrap
    Requester->>Peer: Request missing root
    Peer->>Running: StoreItemsMessage
    alt Before repair: sender is None
        Note over Running,Requester: Response is discarded and the request expires
    else After repair: existing sender is retained
        Running->>Requester: Forward StoreItemsMessage
        Note over Requester: Existing peer and state checks still apply
    end
```

### MVE

The transition regression creates a response channel, approves genesis, waits
for the engine to become `Running`, and sends a `StoreItemsMessage` through the
engine's message handler. It asserts that the receiver obtains that same
message. The message has empty item vectors because this example tests routing,
not state-content validity. With the previous `None` argument, the receiver has
no message and the assertion fails.

```bash
run_regression casper mod engine::genesis_ceremony_master_spec::make_transition_to_running_state_after_block_approved
```

See the [transition test](../../casper/tests/engine/genesis_ceremony_master_spec.rs).
Separate startup, running-engine, and state-recovery regressions retain rejection
of state chunks from an unsolicited peer. In the corrected local multi-validator
run, the bootstrap imported 22 requested states with zero fetch-deadline failures;
the prior run had zero imports and seven deadline failures. That finite run is
integration evidence, not a guarantee of network availability.

## Compatibility and verification limits

The repairs preserve the existing block-ordering algorithm, finalization
thresholds, LFB, order floor, execution rules, and timeout values. Change 4 does
alter whether missing local state is treated as retryable or invalid; its root
and structural preconditions are essential to that correction. Changes 3 and 5
repair restoration and startup wiring. They should not be described as having
no effect merely because they leave the consensus rules unchanged.

The five groups span API adapters, runtime setup, executor metadata, startup,
tests, and formal evidence. They are not five individual lines or commits:

| Local commit | Main contribution |
| --- | --- |
| `57ff2f88b` | Protocol-aware exploratory origins |
| `49484cc14` | Canonical restoration and execution reports |
| `5888d8547` | Execution-boundary tests and formal evidence |
| `90b817ff1` | Native compact transfer summaries |
| `dd07e58a7` | Integration with merged canary, including explicit replay roots and the updated fixture budget |
| `19ba663f3` | Required-history limitation, removed by the checkpoint import |
| `875fd627a` | Missing attested-state classification |
| `724a3fad9` | Bootstrap response-channel routing |
| `10706663e`, `28df02645`, `406b79e55` | This document and the first strict gate record |
| `528766daf` | Merge of `ca-canary` `5f7b930c1` |
| `18ee02e20` | Clippy fix in the conservation test |
| `13c38fc41` | Transfer summaries from the execution record and the live report retry |
| `d065e4225` | Removal of the unused report refusal path |
| `7952c6dbc` | Merge of `ca-canary` `59257ee1a` |
| `c4cb42fed` | Merge of `ca-canary` `f490fbbe9`: deploy admission refuses a phlo limit below the parsing cost. No file of this branch changes |
| Next commit | Checkpoint import, the order floor step on return, the timer correction, and the wait of the racing-block test |

The racing-block test
(`validators_agree_on_racing_blocks_without_merging_or_replaying_on_the_consensus_path`)
failed on a loaded host before this branch changed it, also at `7952c6dbc`. The
cause is in the test. A block becomes canonical only when a later block cites its
record, and a proposer cites a record only after it executes the block. The test
proposed 24 blocks and then only waited. On a loaded host, the proposals ended
before the executors reached the proposers' own blocks. The executors then ran
all ordered blocks and stopped at three canonical blocks, with no block left to
cite a record. The test now proposes an empty block between waits, as the other
waits of the file do. With this wait, it passed in 3 of 3 runs at a load of 6 to
11; without it, it failed in 3 of 4 runs.

At implementation commit `724a3fad9`, the default-feature workspace run selected
8213 tests: 8199 passed and 14 failed in the host environment. Thirteen require
an isolated container and passed there. One unchanged snapshot-permission test
passed with the usual `umask 022`; the first run inherited `077`. Thus all 8213
selected tests have passing results across the runs. The initial host command
was not green. It skipped 114 tests. Workspace doctests passed three tests and
ignored one example. Optional Chroma and PyTorch features were not enabled.
The [verification record](../cbc-evidence/protocol-7-execution-repairs.md)
holds the targeted results of the later review changes.

The [checkpoint model](../../formal/tlaplus/protocol7/CheckpointImport.tla) covers
the import and the order floor. TLC found no error in 50505 distinct states. Its
four negative controls accept a missing block, a wrong root, or a short window,
or keep the old order floor. Each control violates its intended invariant. Three
Rocq theorems cover the root check and condition 7.

The first formal extension checks decisions about origins, genesis identity, execution
roots, rollback, and historical priors. TLC explored 144 states in the clean
model; all eight negative controls failed on their intended invariant. Rocq
checked the six added theorems and the proof kernel accepted the package. These
are decision-level proofs. They are not a proof of the complete executor, network
restoration, or bisimilarity of the implementation to a distributed model.

Hosted CI and final qualification of the exact merged `ca-canary` revision remain
separate. The first
[strict gate result](../cbc-evidence/runs/protocol7-execution-repairs-20261207/discharge.json)
found four mandatory files in the branch changes. Three retained unresolved claim
records that were unchanged from merged canary `4ae48140c`, and the gate exited
with code 4. The review round waived those four claims with recorded reasons:
the branch does not change the behavior that they cover, and each claim was
already unresolved at merged canary `5f7b930c1`. The
[current strict gate result](../cbc-evidence/runs/protocol7-execution-repairs-20261214/discharge.json)
exits with code 0: one mandatory file is discharged, and three are waived. A
waiver records a rationale; it is not a discharge. Direct model, proof-kernel,
Rust, and local network results do not constitute a complete CbC discharge or
independent maintainer acceptance.
