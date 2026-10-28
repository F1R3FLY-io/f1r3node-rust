# F1R3Lang evaluation composition

The `node` feature `mettail-frontend` connects the MeTTaIL-generated Rholang
parser to the existing node interpreter. It changes the public eval/REPL
frontend, not the interpreter or the consensus deployment protocol. Activation
requires the checked preparation, installed-language matcher, and end-to-end
application tests to pass together; this document is not a passing-test receipt.

## Request contract

Each request is serialized against its runtime. The generated parser runs once;
the checked preparation session admits imports and constructs one owned
`PreparedProgram`. Display borrows that artifact. The existing signed, metered
interpreter consumes the same artifact without parsing source again.

The frontend calls the generated `Proc::parse_via_wpda` entrypoint, also used
by inline-module installation tests. This entrypoint applies the parser's
existing elected-source semantics and complete-input checks. The adapter adds
no candidate ranking, source reparse, or enumeration-limit increase; parser
errors remain preparation failures. A successful elected parse is not a claim
that the source has a unique derivation or that every ambiguity was preserved.
Exhaustive ambiguity preservation remains a separate parser obligation.

One `RholangLanguageRuntime` owns installed-language capabilities for all
install, parse, construct, pattern, semantic, and theorem services. The matcher
uses that same instance. Registration checks compare the actual system-service
URNs, channels, and body references before constructing the node runtime.

Preparation failure publishes no program. Execution errors and undecidable
guard refusals restore the existing RSpace soft checkpoint before the request
returns. A false guard is not an error. This checkpoint covers RSpace state;
it does not claim to undo external effects or successful language installations
already performed by system services. Request cancellation/unwind recovery is
not an additional guarantee of this composition.

## Host policy

The server requires all of these environment settings at startup. There is no
implicit unlimited evaluation budget. The source program cannot change them.

| Setting | Meaning |
| --- | --- |
| `F1R3LANG_EVAL_PHLO` | Positive host-funded token grant per evaluation, below the maximum signed 64-bit value |
| `F1R3LANG_MAX_SOURCE_BYTES` | Source byte limit, checked before the blocking-worker source copy |
| `F1R3LANG_MAX_IMPORT_ENTRIES` | Maximum caller-import entries |
| `F1R3LANG_MAX_IMPORT_NODES` | Maximum admitted import structural occurrences |
| `F1R3LANG_MAX_IMPORT_BYTES` | Maximum import payload bytes |

For example, an operator may explicitly select the following local-test policy.
These are example grants, not measured minimum requirements or production
recommendations:

```sh
export F1R3LANG_EVAL_PHLO=10000000
export F1R3LANG_MAX_SOURCE_BYTES=1048576
export F1R3LANG_MAX_IMPORT_ENTRIES=1024
export F1R3LANG_MAX_IMPORT_NODES=1000000
export F1R3LANG_MAX_IMPORT_BYTES=16777216
```

Cost accounting meters only COMMs (compute) and stored bytes (storage). The
decision record DR-131 removed host-work metering from cost accounting. User
decision 1 of 2026-10-16 extends that removal to F1R3Lang. Thus the node no
longer reads `F1R3LANG_LOOKAHEAD_HOST_WORK`, `F1R3LANG_PREPARATION_WORK` or
`F1R3LANG_PREPARATION_UNITS`, and an exported value has no effect.

The node's trusted standalone composition binds the evaluation runtime's
phlogiston budget once to the lookahead service. The service charges each
committed sandbox COMM back to that budget. Source code cannot set or change
the binding. This local authorization is only for the standalone evaluator. It
is not a consensus event-epoch choice: block execution and replay require the
separately adopted genesis policy.

This feature requires the native-operation profile audited by MeTTaIL's
`runtime/build.rs`: the standard x86-64, 64-bit Rust compiler at commit
`2e2b193f8ada105f27608b7be81c293e0d7292cb`, distributed as
`nightly-2026-09-03`. The older default node toolchain does not enable that
profile. It can compile the feature, but checked preparation then refuses
profile-dependent operations with `UnsupportedProfile`. This refusal protects
the correspondence between native-operation bounds and the audited standard
library; do not override its configuration flags to force acceptance.

Select the audited toolchain explicitly when building the existing node:

```sh
cargo +nightly-2026-09-03 build --locked -p node --features mettail-frontend
```

Use that binary's existing `run --standalone`, `eval`, and REPL commands.
The standalone ceremony-master configuration can initialize without a validator
private key. Public eval does not require a validator identity. A validating
node requires its separate validator configuration.

Use separate data and ports when another node already runs on the machine.
The six port settings follow the [configuration precedence rules](README.md#config-mapping).
For the complete Regex application, allow a longer client wait explicitly:

```sh
target/debug/node --grpc-host=127.0.0.1 --grpc-port=40402 \
  --grpc-max-recv-message-size=33554432 eval --timeout 10m --language rho \
  ../mettail-module-dev/mettail-rust/rholang-runtime/tests/fixtures/regex_gslt_application.rho
```

`eval --timeout` accepts a positive duration such as `30s`, `1500ms`, or `10m`.
Its default remains `30s`; durations outside the platform clock range refuse
before connection. The limit applies separately to each evaluation RPC,
including server preparation and execution, not to the entire batch of files.
File reading is outside this RPC limit, and the connection timeout remains
five seconds. Increasing the wait does not change host funding, source and
import size, or semantic-work limits. Expiration stops the client's wait; it does not
guarantee cancellation or rollback of work already running on the node.
The example also explicitly permits a response of up to 32 MiB using the
existing receive-size option: the complete application's verbose storage dump
can exceed the client's default 16 MiB limit. This is a client response-decoding
limit, not a change to server execution budgets.

Non-standalone startup explicitly refuses. The generated source parser keeps
its existing canonical generalized-LL and ambiguity-realization limits.
Source-byte and import limits do not substitute for those parser limits.
Installed-language parsers use the existing finite `RuntimePolicy` defaults.
The host grants the existing native FLT rights without guest publication or bridging authority.
The compiled host profile separately receives its required `Bridge` grant for checked guest/host projection.
Compile-time guard discharge is disabled on this route so runtime guard evaluation remains visible.

## Versioned Registry startup

The standalone eval runtime installs the embedded production
`VersionedRegistry.rho` contract before accepting an application. It first
observes the five fixed registry channels: three legacy registry channels,
the internal versioned-registry channel, and the public
`rho:registry:1.0.0` channel. A *forwarder* is the existing one-shot bootstrap
receiver that returns the raw channel to trusted registry source. An *installed
contract* is the persistent receiver on that channel. The check includes each
receiver's join count and message-argument arity, not merely its number of
channel bindings.

| Observed eval RSpace | Startup action |
| --- | --- |
| All five channels empty | Run the existing registry bootstrap, then install the embedded versioned-registry source. |
| All five channels have exactly the bootstrap forwarder | Install the embedded source without bootstrapping again. |
| Legacy forwarders remain; internal and public channels have the expected persistent API receivers | Reuse the existing installation without another source compilation or checkpoint. |
| Any partial or unexpected combination | Refuse startup without installing over that state. |

For the two installation cases, startup compiles only the embedded trusted
genesis source, executes it through the existing interpreter, checks the
execution result and installed channel shapes, and commits one RSpace
checkpoint. A failed installation restores the preceding soft checkpoint and
refuses startup. Reopening the committed eval store takes the reuse path. The
state model in `formal/rocq/cost_accounted_rho/theories/EvalRegistryStartup.v`
proves that an installed state does not trigger another bootstrap; the runtime
tests compare the actual fixed-channel shapes across fresh startup and restart.
This structural check establishes idempotence of the trusted local startup
path. It is not a cryptographic attestation of an externally supplied RSpace.

The trusted registry source is baseline node startup material, not a second
parser for application source. Once startup completes, a Rholang application
can publish a GSLT value through the versioned registry, retrieve it by its
explicit `rho:lib` URI and version, and pass the retrieved value to `install!`.
The application itself still receives exactly one checked MeTTaIL preparation.

## Deliberate boundaries

The installed-language service still receives an empty immutable
`RegistrySnapshot`; it does not directly resolve arbitrary registry URIs on
behalf of `install!`. The in-Rholang publish/retrieve path above is distinct
from that host snapshot interface. Filesystem loading remains unavailable;
no filesystem I/O implementation is introduced.

Signed deploys, exploratory deploys and queries implemented by exploratory
source execution, bond-status queries, and legacy LSP validation explicitly refuse under this
feature before invoking their legacy source paths. Non-source state queries
remain separate. This is not a production consensus/replay cutover. A service
constructed without the shared F1R3Lang composition also refuses evaluation;
it cannot silently fall back to Tree-Sitter. Incoming Casper peer packets
explicitly refuse without decoding or executing their source.

The frozen source-route inventory distinguishes the admitted application path
from trusted baseline startup and separately built tools:

| Inventory family | This composition |
| --- | --- |
| Node eval/gRPC | Single checked MeTTaIL preparation and existing metered execution |
| LSP validation | Explicit refusal before legacy validation |
| Casper deploy admission | Public HTTP/gRPC deployment and peer packet ingress refused |
| Casper interpreter utilities | Not called by admitted eval; new public/peer source ingress refused |
| Casper runtime queries | Public exploratory and bond-status routes refused |
| Standalone Rholang CLI binary | Separate legacy tool, not used by the node eval client or service |
| Source artifact builder | Existing trusted genesis/bootstrap source remains baseline startup, not admitted application source |

This distinction does not claim that legacy parser code is removed from the
binary or that arbitrary historical-chain replay is supported by the new
frontend. Production consensus and replay activation remain separate work.

## Verification boundary

The node's `PreparedProgramAdmission.v` model proves exact prepared-artifact
handoff, single preparation, metered funding, and checkpoint-wrapper laws.
The bridge's preparation models supply its resource/session contracts. These
are model proofs with source correspondence, not a proof of all Rust code.
`ProviderRegistration.v` additionally proves the finite registration check:
accepted candidates avoid reserved keys and every earlier registration, the
successful roster is unchanged, and refusal publishes nothing. Actual channel
equality and enumeration of the built-in Rust definitions remain source
correspondence obligations.
Focused tests cover explicit policy refusal, real registration collisions,
single preparation without source reparse, and unconfigured-route refusal.
The actual Regex application through the public service remains the decisive
integration test.

## Projection integration check

The focused projection witness calls the actual `Repl::eval` service with an inline language declaration.
It uses the production installation policy and the existing CostV2 runtime.
Its `Flag` category has ordinary `On` and `Off` constructors without a native Boolean carrier.

Two named projections use opposite Boolean tables.
The test covers both Boolean values, both declaration orders, and both projection directions.
It decodes the complete V3 replies and checks receipts against each installation's current image.
Reverse results fill ordinary typed holes and must equal independently authored `box(on)` or `box(off)` terms.
Raw host Boolean fills and missing relation names must refuse.
An unknown projection name fails before the service has reply authority.
The test sends this request in a separate evaluation and checks rollback of the stored handle and valid output.

The same fixture tests the separate V2 named terminal-observation selector.
True terminal evidence admits the original guest result with its complete receipts.
In this single-result fixture, false terminal evidence leaves no accepted result and returns the existing observation refusal.

The test is `prepared_route_tests::projection::actual_named_projections_and_reverse_typed_holes_use_public_route`.
The companion Regex test covers the practical application, completed-computation projections, and actual guarded communication.
The MeTTaIL evidence map at `docs/design/audits/flt-boolean-e2e-proof-property-map.json` records their execution status and source identities.
It separately links the Boolean model laws, retained runtime properties, and failure and revocation controls.
These checks do not establish consensus activation or arbitrary-host codec support.

## Run the focused application check

From this node worktree, with the audited compiler selected, run:

```sh
cargo +nightly-2026-09-03 test --locked -p node \
  --no-default-features --features mettail-frontend --lib \
  rust::api::repl_grpc_service::prepared_route_tests \
  -- --nocapture --test-threads=1
```

The application source is the sibling workspace file
`../mettail-module-dev/mettail-rust/rholang-runtime/tests/fixtures/regex_gslt_application.rho`.
It contains the complete `Module RegexGSLT` and `Theory Regex`, declared rewrite
rules, installation, qualified FLT construction and matching, semantic
observations, and a regex `where` guard. The test calls the actual `Repl::eval`
service with that source and inspects the existing interpreter's RSpace.
It does not substitute a test evaluator or native regex engine.

Expected observations are nullable `true`, derivative `a*`, full match `true`,
search byte span `[2,6)` containing `λλ`, replace-first `xba`, replace-all `xbx`,
and guarded consumption of `abcb`. The nonmatching `ax` remains on the input
channel. The application explicitly projects guest values to strings for stdout.
The derivative displays as `(PStar (PLiteral "a"))`. Search displays `λλ`, and
replacement displays `xba` and `xbx`. Stored captures retain their structural
guest `Text` representation. The test independently derives the declaration's
language commitment and compares the reflected values and their metadata.

The conjunction guard consumes `abcb` and retains `ax`. The disjunction guard
consumes `ax`. Lookahead reports one nullable trace and two distinct choice traces.
The mixed trace count equals half the combined lengths of those two guest traces.
This counts each possible position of the host COMM in each guest trace.

The other tests in this group check one-time preparation, unavailable-route
refusal, finite funding, rollback, and clean subsequent requests. This focused
check is separate from standalone CLI startup, production deployment/replay,
and the campaign's final acceptance gates.

The finite-funding tests measure successful public sends before they select
the exercised grant. CostV2 charges measured storage bytes, so one send can
cost more than one token. The exhaustion grant permits each individual send
but cannot fund the complete three-send request. The test requires an accepted
produce event, preserves prior data, and rejects every partial output.
The next `Nil` request must clear the event trace and restore the full grant.
Preparation refusal must preserve storage, cost, and events.

`VaultBackedByteAccounting.v` proves the byte-charge formula and trace sum.
The existing `produce_introduction_is_exact_canonical_footprint` property
checks the implementation formula. The public controls check exact stored
values and require total cost to equal the sum of produce-event weights.
Diagnostic reduction, primitive, and substitution events consume no funding.
The controls reject COMM and consume events because their sends have no receivers.
`RuntimeBudgetRefinement.v` proves exhaustion, permutation invariance, and
request reset. Its existing generated accounting properties check these laws.
The public tests connect these contracts to the admission and rollback laws
in `PreparedProgramAdmission.v`.
