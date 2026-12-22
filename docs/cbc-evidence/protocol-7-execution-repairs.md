# Protocol 7 execution API and restore repairs

The [design explanation and minimum viable examples](../designs/protocol-7-execution-repairs.md)
describe the five repairs, their causes, and their compatibility boundaries.

These changes started from `ca-canary` revision
`9593b72777031d86d6d9a182da346dc136c5c389`.
The branch also integrates merged canary
`4ae48140c34a417d7925ed1b8deb5135fadf9ec1`, and merge `528766daf` integrates
merged canary `5f7b930c16fede3ce2bd6a90e55f7248b97b9a4c`.
The implementation branch is `ca/fix-execution-api-and-restore`.
Tracking epic: `ca-execution-repairs-20261204`.
The exploratory repair is commit `57ff2f88b`. Canonical restore and reporting
are commit `49484cc14`.

## Changes

Exploratory reads configure origin retention for the selected block's protocol.
The existing seal checks, query limits, selected root, and write isolation remain
in force. No funded key is required for a public read.

Protocol 7 restoration skips the legacy mergeable-channel replay. A joining node
imports the executor checkpoint from its bootstrap and checks it against the
approved block's earlier execution attestation before startup. It does not move
the approved LFB. It moves the order floor up to the approved block, and never down. A restart uses the persistent executor and
conservation indices, including when the genesis body has since been pruned.

An earlier revision requested block history from genesis and executed it again.
Peers that had deleted old block bodies could not serve it, so three testbed
suites failed: `peer-join`, `validator-rejoin`, and `synchrony-behavior`. The
[design](../designs/protocol-7-execution-repairs.md#3-restore-execution-without-moving-the-lfb)
describes the checkpoint import that replaces it, its trust boundary, and its limits.

Reports select the canonical target record and use `BlockExecutor::replay_after`
with `ReportingRspace` capture. The replay checks outcomes, settlement, and roots.
Reports expose actual native call and response payloads. User events carry the
USER phase; no legacy precharge or refund events are synthesized. Empty user
phases retain a phase marker. Conflict, failed, unexecuted, and void outcomes
are marked failed. Execution that is not yet available returns HTTP 503 and
remains eligible for report recovery. A block's record becomes available only
after a later finalized block cites it, so the live report at finalization finds
no record. The live handler then requests report recovery for each error that
recovery retries, and recovery tries again at increasing intervals, up to one
minute, until it can publish the `transfers-available` event.

Native `rho:rev:wallet` calls keep the protocol 7 interface: method name,
argument tuple, and return channel, on the native wallet channel. Consumers
must decode that interface rather than assume the old six-argument vault
transfer channel. This repair does not change native transfer behavior.

The compact HTTP, gRPC, and WebSocket transfer summaries of a protocol 7 block
other than genesis come from the block's execution record. Each settled REV
movement of a completed deploy appears with its exact decimal amount, in journal
order. The movement can come from `transfer` or from another wallet operation,
such as `fundGrant`. Report events add only refused `transfer` calls, with their
reasons. Every deploy in a successful report receives a list, as for protocol 1,
and `null` keeps its documented node-level meaning. A report whose record is not
available leaves every deploy of that block unavailable. Address owners retain
base58 addresses. Other native owners use `wallet:<hex>` with the canonical
wallet-channel hash, so custody wallets are not confused with address wallets.
Protocol 1 blocks and genesis keep the legacy summary decoder.

An earlier revision decoded every movement from report events. It returned
`null` for a deploy whose call had an unparsable recipient or shared a return
channel, and it omitted movements by wallet operations other than `transfer`.

The canary integration gives reporting runtimes the explicit replay root required
by the updated runtime API. Genesis replay starts from the empty root. It retains
the upstream checks that complete both state and block downloads before the
approved anchor becomes visible. Exploratory calls retain the upstream separate
cost and gross-charge values, with protocol-specific origin retention.

Protocol-7 validation can receive an attestation before this node has its state
root. The previous availability guard treated that absence at a genesis anchor
as corruption and recorded `InvalidTransaction`. A live run rejected block 55
for a missing root, then accepted the same block about six minutes later.
Validation now allows the existing state fetch and retry when the block passes
protocol-7 structural checks, the missing root equals its attested root, and
any known canonical execution agrees with that root. This does not accept the
block before validation. Legacy corruption checks, unrelated missing roots,
known root mismatches, finalization rules and timeouts retain their behavior.
All 118 block-ingest unit tests pass, including the missing-root decision,
conflicting-root rejection, legacy corruption guard, storage failures and
bounded fetch/retry regressions. Fresh network verification remains separate.

The genesis ceremony now passes the existing state-response channel into the
running engine, as the other startup paths do. The bootstrap previously passed
`None`, so it discarded responses to its own runtime state requests. In the
2026-12-07 live run it served a requested root at 15:19:16 UTC, but the fetch
expired at 15:21:06 UTC. This delayed bootstrap progress and prevented a late
validator from catching up. The transition regression checks that the requester
receives state responses after the ceremony. The change preserves peer checks, request bounds, timeouts,
execution rules and finality. All 35 focused startup, running-engine and
state-recovery integration tests pass, including the ceremony transition and
rejection of state chunks from an unsolicited peer.

## Verification

The tests use the default Cargo feature set and the existing build cache.
Run the affected groups from the repository root:

```bash
for group in \
    exploratory_deploy \
    api::block_report_api_test \
    v6::block_executor_spec \
    v6::conservation_spec \
    v6::close_charge_spec \
    multi_node::v6_engine_state \
    engine::initializing_spec; do
    scripts/ci/run-tests.sh cargo test --locked -p casper --test mod "$group" -- --test-threads=4
done
scripts/ci/run-tests.sh cargo test --locked -p casper --lib rust::v6:: -- --test-threads=4
cargo check --locked -p node --tests
scripts/ci/run-tests.sh cargo test --locked -p node --lib -- --test-threads=4
```

The new restore test starts with separate runtime state, replays genesis and
canonical records, checks exact balances of 600 then 700, and checks that a
duplicate transfer does not run twice. It also checks preserved floors,
restart, historical report context, a wrong attested root, and missing genesis
evidence. The report tests check native participants and amounts, success and
rejection responses, delayed continuations, repeated reports, unchanged source
state, altered records, deploy order, and whole-block rollback.

The [decision model and proofs](../../formal/rocq/protocol7/README.md) cover the
stated boundary decisions. They do not prove the full executor or restoration
algorithm. Hosted CI has not been run for this branch. Local client networks have
exercised fresh validator restoration, bonding, activation and withdrawal.
No image or handoff pin was changed. Final application acceptance must use these
repairs after merge into `ca-canary`.

The targeted Rust run passed 217 tests: 8 exploratory, 20 report API,
1 block executor, 9 conservation and restore, 19 close and rollback,
4 engine state, 15 initialization, and 141 executor unit tests.
One pre-existing conservation benchmark is ignored. Node test compilation
passed. These are targeted results, not a whole-workspace result.

All 510 node-library tests passed after the compact-summary adapter, including
26 transfer-summary regressions across the native and legacy paths. A captured
live native trace and the compact HTTP response agreed on the same successful
transfer, participants and exact amount of 1000000. A separate consumer decoder
also read that trace and produced the same result. The live fixture used the
locally built binary with cached container runtimes; no image was built.

At commit `90b817ff1b40d87c59b4aef518b093aa05954ba5`, the full default-feature
workspace run selected 8159 tests across 198 binaries. It passed 8146 tests;
13 process-control tests stopped at their explicit container requirement.
The compiled process-control suite then passed 19 tests in its required isolated
container, including all 13 host failures. One existing root-only fixture was
ignored. All 8159 selected tests therefore have passing results across these
runs; this was not a single green host invocation. The host run skipped 114
tests. Workspace doctests passed three tests and ignored one example across
16 members. Optional Chroma and PyTorch features were not enabled. These results
apply to that commit, not to later merges.

For the integration with `4ae48140c`, all workspace test targets compile.
The affected node, RSpace, execution, report and restore selection ran 1480 tests:
1479 passed and one report fixture failed. Its recorded outcome was `Exhausted`,
with 1000 phlogiston consumed and no block rollback. Upstream now holds refunds
until evaluation finishes, so the old fixture budget could not cover its gross
charges. The delayed-continuation fixture now offers 10000 phlogiston; the other
fixtures retain their existing limits. All nine conservation and report tests
then passed, including late restore and restart; one existing benchmark remained
ignored. The node binary also builds. This is focused merge verification, not a
full workspace execution or final merged-canary application acceptance.

For the review round after merge `528766daf`, the node selection for reports,
summary enrichment, gRPC, the web API, and runtime setup passed 148 tests. They
include five summary unit tests, one property test over generated settlements
and event streams, the summary source test, and two report retry tests. The
retry test failed before the live report handler requested recovery, and it
passed afterward. The casper report and conservation selection passed 30 tests,
including the error classification table; one existing measurement test remained
ignored. Formatting is clean, and clippy reports no warnings for all workspace
targets. Local links in the changed Markdown files resolve. These are targeted
results, not a full workspace run.

Both Rust clients' live suites then ran against a node built from the same
source. The node executable has SHA-256
`640fa8a6a629458529a904d54c393af7e270472dba227dc40e7bd1fab5feab66`. It was built
with `cargo build --locked -p node --bins` and
`RUSTFLAGS='-C target-feature=+aes,+sse2'`. A local test image added the
executable and its eleven host libraries to the existing container base
`sha256:9c99b0e76300a1e85e6c7f2f8323c4a713a7d0eab2f4641a8d526f19376959fb`. The
image's entrypoint runs the executable through the host dynamic loader, as the
candidate acceptance did. The suites ran from scratch copies of the generic
client at `c9c7f8d05545c29c2ac5174bbed843c0baf9cafa` and the maintained client at
`26bbb0adef65de8316bd50ae9670c5fe1957386c`, with three changes:

- The shards' host ports moved from the 404xx range to the 424xx range, because
  another local service held three of the default ports.
- Each copy's manifest has an empty workspace table, because the copies were
  inside this repository.
- Each run skipped the network-health test. That test polls the CLI's built-in
  ports, which the moved shards do not use.

| Client | API and transfer tests | Late-validator lifecycle tests |
| --- | --- | --- |
| Generic | 21 passed | 3 passed |
| Maintained | 33 passed | 3 passed |

The transfer tests include the block transfer check on the read-only node. The
lifecycle tests check the genesis bonds, restore and bond a late validator until
it is active, and check the quarantine of unbonded stake. These are local
results, not a hosted CI run.

TLC checked 144 distinct states in the clean decision model. Each of its eight
negative controls failed on the intended invariant with exit 12. Rocq compiled
the extended `Protocol7.MainTheorem`; `coqchk` accepted it. The six added
theorems are closed under the global context. These results cover the decision
functions described in the claim, not full network bisimilarity.
The TLC gate fixture passed its 115 expected-violation classification checks.

The pinned external runtime was installed outside the repository on December 7.
The [strict discharge result](runs/protocol7-execution-repairs-20261207/discharge.json)
covers all 40 changed files relative to merged canary `4ae48140c`.
Four files have mandatory CbC attributes. One reports discharged, and three
retain unresolved claims, so the command exits with code 4.

The unresolved claims concern deploy reconciliation, the Casper buffer, chain
quarantine length, and node observation. Their claim records are unchanged from
that merged canary base. This comparison does not constitute a baseline gate run.
The direct model, kernel, and Rust checks above remain separate evidence.
No complete CbC discharge or independent maintainer acceptance is claimed.

On December 14, the runtime for the current lockfile was installed outside the
repository. The four unresolved claims were waived with recorded reasons. Each
reason states the branch's change to the file and that the claim was already
unresolved at merged canary `5f7b930c1`:

| File | Claim | Change on this branch |
| --- | --- | --- |
| `casper/src/rust/api/block_api.rs` | Deploy reconciliation | An exploratory deploy uses the protocol version of its block. |
| `casper/src/rust/casper.rs` | Casper buffer release | The protocol 7 executor restore runs before engine start. |
| `casper/src/rust/casper.rs` | Chain quarantine length | The same restore runs after startup adopts the consensus parameters. |
| `scripts/ci/check-tla-invariants.sh` | Node observation | The gate registers the protocol 7 model area. |

The [strict discharge result](runs/protocol7-execution-repairs-20261214/discharge.json)
covers every file that the branch changes relative to merged canary `5f7b930c1`.
It exits with code 0: one mandatory file is discharged, and three are waived.
A waiver records a rationale. It is not a discharge or maintainer acceptance.

## Checkpoint import verification (December 22)

These results apply to the working tree of the checkpoint import commit on top of
merge `c4cb42fed`, which integrates merged canary `f490fbbe9`.

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | No warnings |
| `cargo nextest run -p casper` (debug) | 2626 passed, 29 skipped |
| `cargo nextest run -p node -p models -p block-storage -p rspace_plus_plus` (debug) | 1826 passed, 17 failed, 9 skipped |
| `cargo test --workspace --release --doc` | 3 passed, 1 ignored |
| TLC, `Protocol7` and `CheckpointImport` | No error; 144 and 50505 distinct states |
| TLC, 13 negative controls | Each exits 12 on its configured invariant |
| `scripts/ci/test-check-tla-invariants.sh` | 126 controls classify exactly |
| Rocq `Protocol7.MainTheorem` | Builds; `coqchk` accepts it; 20 theorems closed under the global context |
| Strict CbC discharge against `ca-canary` | Exit 0; one file discharged, three waived |
| lychee, changed Markdown files (offline) | No broken local links or anchors |

The 17 failures are the `soak_observer` tests. The observer refuses an
executable larger than 512 MiB, and the debug test binary is larger. No file under
`node/` changes.

The racing-block test of `casper/tests/multi_node/v6_order_then_execute.rs`
failed in 3 of 4 runs at `7952c6dbc`, before this change. With the new wait, it
passed in 3 of 3 runs of a scratch copy at a load of 6 to 11, in 3 concurrent runs
at a load of 14, and in both full runs.

### Testbed

The testbed suites ran at `asi-chain-testbed`
`11fc4397250dc5fb4daad0658b25e98d8a357d76` on a local single-node kind cluster
with the `mid` resource profile and the node defaults, including mergeable-channel
GC and block-store GC. The runner ran outside the cluster.

The node executable is a release build of the working tree, with SHA-256
`ed3f4fa018a852df03dbce3a3e762b0b109123b1d7ac706ef92372992a941140`. It was built
with `RUSTFLAGS='-C target-feature=+aes,+sse2'`. A local test image added the
executable and its eleven host libraries to the container base
`sha256:9c99b0e76300a1e85e6c7f2f8323c4a713a7d0eab2f4641a8d526f19376959fb`.
The base entrypoint runs a wrapper that starts the executable through the host
dynamic loader.

Merged canary limits the genesis supply to `2^63 - 1`. The runner funds each test
wallet with `9 * 10^18`, which needs the uint256 change of #1355. A scratch copy of
the runner therefore funds each wallet with `10^17`. That is the only change.

| Suite | Result | Restore evidence |
| --- | --- | --- |
| `peer-join` | Passed, 7 of 7 checks, 36 min 55 s | The fourth joiner started at height 550 with `min_height 215`. Its peers had already deleted the bodies of heights 0 to about 199. It imported 633 executor positions with a gap, turned off its conservation audits with one warning, synced in 60 s, bonded, and proposed. The finalized state agreed on every node at height 809. |
| `validator-rejoin`, `crash` | Passed: synced, network continued, proposal resumed | `validator1` stopped at height 245 for 20 minutes. At its start, the stored state was below the peers' GC horizon, so it ran the state sync with `min_height 313` for the approved block at height 648. It imported 591 positions, closed a gap of 393 blocks in 75 s, and proposed. |
| `validator-rejoin`, `network-partition` | Aborted by the environment | Closing the open connections of the isolated pod needs a runner image in the cluster. A runner outside the cluster has none. |
| `synchrony-behavior`, `sy0.00` | Passed, 9 of 9 checks, 20 min 47 s | The restarted validators found their stored state within the window and resumed without a state sync. The run checks proposals and finalization, not the checkpoint import. |
| `synchrony-behavior`, `sy0.33` | Passed, 9 of 9 checks, 20 min 58 s | As for `sy0.00`. |

The joiners of `peer-join` logged 65 blocks as waiting for attested state. Each
of the 65 blocks validated later on the same node. No node logged an invalid
verdict. Each wait also logs `root not found in store: cannot reset` from the
RSpace root repository at the error level.

These are local results. They do not replace runs on the shared testbed hosts,
and they do not include `ft-aggressive` with 20 validators.
