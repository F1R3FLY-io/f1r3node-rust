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

A request that completes without errors commits the eval RSpace with one
RSpace checkpoint. The service makes this commit after it computes the storage
text of the response, so the commit does not change that response. The storage
text of a later response shows only the RSpace entries that the later request
reads or changes. Entries that only earlier requests changed stay in the
committed RSpace, and a later request can read them. A restart keeps the state
of each successful request, which includes its Registry publications. The
[Registry startup pins](#registry-startup-pins) read these committed
publications.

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

The server also reads one optional setting at startup. The source program
cannot change it.

| Setting | Meaning |
| --- | --- |
| `F1R3LANG_REGISTRY_PINS` | Comma-separated exact `rho:lib` URIs of the Registry modules that startup pins. An absent, empty, or whitespace-only value gives no pins. |

Startup removes the whitespace around each entry. Each entry must pass these
checks, in this order, or startup refuses:

1. The entry is not empty.
2. Each byte of the entry is in `[A-Za-z0-9:._-]`.
3. The entry has the form `rho:lib:1.0.0:<public-key>:<project>:<version>`.
   The namespace must be `lib`, and the service version must be `1.0.0`.
4. The public key is lowercase hexadecimal with an even number of digits.
5. The version is one exact version in canonical form, such as `1.0.0` or
   `1.0.0-rc1`. Patterns such as `*`, `1.*` and `1.0` refuse. The forms
   `01.0.0` and `1.0.0-rc.1` also refuse.

A value that is not valid Unicode, a repeated URI, or more than 256 entries
also refuses startup. Because each accepted entry names one exact version, a
pin resolves only to that version.

The REPL evaluates each request with the placeholder deployer key `00`. A
module that a REPL request publishes thus has a URI of the form
`rho:lib:1.0.0:00:<project>:<version>`. For example:

```sh
export F1R3LANG_REGISTRY_PINS='rho:lib:1.0.0:00:pin-base:1.0.0, rho:lib:1.0.0:00:pin-pair:1.0.0'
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

## Lookahead reply

The public route serves `x!(P)[n]` and `x!(P)[*]`.
The engine runs `P` in a new sandbox and follows every possible trace.
The node selects the every-trace mode. A program cannot change the mode.
A step is one rewrite transition: one COMM of the source program, or one guest rewrite.
The COMMs that a lowering adds to realize one transition are administrative.
They are not steps. Administrative reduction is not a step.

The engine puts one datum on `x`. The datum has two PathMap values:

| Value | Contents |
| --- | --- |
| `success` | Each trace that stopped before step `n`. Each trace that still runs at step `n`. |
| `failure` | Each trace that aborted. The last item is `[code, message]`. |

`[*]` has no step limit. Its `success` value has only traces that stopped.
`[0]` does not make a step. Its `success` value has one trace, `[P, S]`.
`S` is the state of `P` after administrative reduction.

Each trace starts with `P`. The next item is the state before the first step.
Each step adds the next state.
A guest rewrite also adds a proof marker before its state.
The last state of a trace is the continuation of that trace.

A program can continue a trace in two ways:

1. Run the last state as a process.
2. Send the last state again with `x!(state)[k]`.

The first way applies to host processes. An installed FLT state is a term.
A term has no effect when it runs as a process.
The second way gives the same traces as one request with the bound `n + k`.
The new unforgeable names in the traces can be different.
A returned state does not keep the random values that make these names.
The data on one channel can also be in a different order, and so can the
receives on one channel. The engine sorts them by hash values that include
the random values. The state is the same in each case.

An installed FLT state needs an owner binding when a program sends it again.
Use a v2 request with an explicit binding:
`@"^spec-all-v2"!([2, state, [[[], *language, "Category", 0]]], *x)`.
The surface form `x!(state)[k]` has no owner binding for a received value.
The node refuses that request.

A subject can hold an installed FLT as data: in a PathMap key, in a map value
or in a zipper cursor. The public source has no PathMap or zipper literal.
A program can get these values from lookahead replies and from PathMap methods.
A v2 request needs one owner binding for each such FLT, at its child path.
For example, `failure.set("k", flag)` on the empty `failure` value of a reply
gives a map. In `@"held"!(map)`, the value of `"k"` is child 1 of datum 0, and
datum 0 is child 1 of the send:
`@"^spec-all-v2"!([2, { @"held"!(map) }, [[[1, 1], *language, "Category", 0]]], *x)`.
The binding keeps the FLT inert. The FLT stays data, and no step reduces it.
Its owner must be live, but the owner needs no `Reduce` right.
The node checks the owner again before it publishes the reply.

A subject can hold several installed FLTs beside host processes, also of
different languages. Each top-level FLT is a slot, and each slot steps under
its own language handle. Each order of the slot steps is a separate trace.
The surface form `x!(P | Q)[k]` with directly constructed FLTs sends a v4
request. Its grants are the handles that construct the FLTs:
`[4, subject, [*language, ...], []]`. Each FLT takes the one grant of its
language, and the category of its root constructor.

A v4 grant also covers an FLT that the subject holds as data, with no path:
`@"^spec-all-v4"!([4, { @"held"!(map) }, [*language], []], *x)`.
A data FLT needs exactly one grant of its language. Two different handles of
one language need a claim for each slot of that language,
`[["expr", index], *language, "Category", 0]`, and they refuse a data FLT of
that language. The node checks the owner of each slot and each grant again
before it publishes the reply.

Lookahead needs the theory sorts of a language. A theory gets them when it
has a projection, an `oslf` section or a named rewrite block. A theory with
only plain equations and rewrites has no theory sorts, so lookahead refuses
its FLTs.

The sandbox has the construct and pattern services of the language runtime.
A lookahead step is one rewrite transition (owner rule OQ10 (a)), so the
COMMs of these services and of their replies are not trace steps. Thus a
receive body or a `new` body that holds an installed FLT with a run-time
selector runs as in ordinary evaluation.

An installed FLT activates when a host step puts it in process position. The
step is the COMM that runs the body, so activation adds no trace step. A `new`
body runs at once, so its FLT is active at bound zero. A receive body runs
when its COMM fires. A data FLT activates when a body evaluates it. The
lookahead admits each active FLT as a slot under the one grant of its
language. In each later step the slot can reduce by the rules of its
language. A persistent receive gives one slot for each firing. A hole takes
the value that the receive binds when the body runs. A grant without the
`Reduce` right keeps the FLT inert, and the branch continues.

Ordinary evaluation has a gap here. Outside lookahead, the reducer drops an
active FLT, so ordinary evaluation runs only the host part of the body. An FLT
reduces only in lookahead (owner ruling of 2026-12-10). A returned state with
slots continues only through a new lookahead.

A latent FLT is in a receive body, a `new` body, a match case body or guard,
or a branch of a conditional. A v2 owner binding keeps a latent FLT inert,
and its handle joins the grants of the request. A v4 grant keeps a latent FLT
of its language inert. The surface form `x!(P)[k]` gives a v4 grant for each
run-time selector of a latent FLT in `P` that a binder outside `P` binds. A
selector that a binder in `P` binds gets no grant. An FLT in a receive or
match pattern needs no binding. It is inert when exactly one grant has its
language and that grant gives the `Match` right.

A refused request puts no datum on `x`. The node puts one report on `^spec-err`.
The node refuses a request in these conditions:

- An owner binding is forged or revoked.
- The owner bindings do not cover each installed FLT in the subject.
- A v1 request has an installed FLT in its subject.
- An owner binding names an installed FLT in a pattern.
- A v4 request has a latent FLT without exactly one grant of its language.
- An FLT in a pattern does not have exactly one grant of its language that
  gives the `Match` right.
- A v4 request has a data FLT without exactly one grant of its language.
- An unclaimed top-level FLT of a v4 request has no single grant of its
  language, or its root constructor gives no single category.
- A state contains a system continuation.
- A state contains a waiting receive with cost authority.
- The host cannot pay for the sandbox COMMs at settlement.

A trace that uses all of its phlogiston in the sandbox goes to `failure`.
A host step also goes to `failure` as one trace when it activates an FLT in
these conditions:

- The FLT does not have exactly one grant of its language. A host-only
  request has no grant.
- The construct request of the FLT names another handle than that grant.
- The FLT holds an unforgeable name, or its construction fails. A fill that
  holds a name makes the construction fail.
- A method, a match, a conditional, a bundle or a cost-signed term of the
  body can reach the FLT.
The engine also writes provenance data on `^spec-success`, `^spec-failure`,
`^spec-truncated` and `^spec-delivery`. These channels are not part of the reply.

The model
`[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/runtime_grammar/theories/LookaheadBoundedTraces.v`
states these laws. The property map
`[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/runtime_grammar/property-maps/LookaheadBoundedTraces.json`
links each law to its tests. The model
`[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/runtime_grammar/theories/LookaheadLatentActivation.v`
states the laws of activation, and its property map
`[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/runtime_grammar/property-maps/LookaheadLatentActivation.json`
links them to their tests.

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

## Registry startup pins

Registry startup pins give `install!` a fixed set of Registry modules. The
operator lists exact `rho:lib` URIs in the optional `F1R3LANG_REGISTRY_PINS`
setting (see [Host policy](#host-policy)). Startup reads each listed module once
from the committed eval registry and checks it. Startup then keeps the checked
modules in one immutable snapshot for the life of the process. `install!`
resolves a Registry module only through this snapshot. With no pins, the
snapshot is empty, and each Registry lookup finds nothing.

### Fill

Startup fills the snapshot after it installs or reuses the versioned registry,
and before the REPL service exists. The fill has these steps:

1. The node generates one trusted Rholang program. For each pinned URI, the
   program calls the public `lookupVersion` method with `Nil` as the notify
   channel.
2. The legacy compiler compiles this program. Each reply channel is an
   unforgeable name that only the node holds. The program is not admitted
   application source.
3. The interpreter evaluates the program under an RSpace soft checkpoint.
   Startup reads the replies and then always restores the soft checkpoint.
   The fill thus changes no eval RSpace state and makes no commit.
4. Startup decodes each reply as a closed canonical value.
5. Startup accepts two payload forms: a `mettail-registry-module/1` record map,
   or a `mettail-ddl-ast/2` value of a `Module`. Startup elaborates a `Module`
   value under its real URI with the compiled host profile. The result is a
   record with an empty `source` string and `Nil` signatures.
6. Startup orders the pins by their imports. The order of the entries in the
   setting does not change the result.
7. For each record, startup runs the Registry graph check of install by URI.
   The check follows each dependency edge of the record. It checks the trust
   and the exact content commitment of each record, the resource limits, and
   the absence of cycles. The check lowers no export and installs no language.
8. Startup logs the URI, the module name, the export names, and the content
   commitment of each pin.

The diagram shows the order of the startup steps. A refusal at any step stops
the node before the REPL service exists. The section [Refusals](#refusals)
gives each refusal and its error text.

```text
 F1r3langComposition::from_environment
   │ read F1R3LANG_REGISTRY_PINS ──── refusal ────► refuse startup
   ▼
 ensure_eval_registry
   │ install or reuse the versioned eval registry
   ▼
 fill_registry_pins
   │ evaluate the fill program under a soft checkpoint
   │ (one lookupVersion call for each pinned URI)
   │ read the replies, then restore the soft checkpoint
   ▼
 decode each reply ──── refusal ────► refuse startup
   │ record map, or Module value elaborated under its URI
   ▼
 order the pins by their imports ──── refusal ────► refuse startup
   │
   ▼
 Registry graph check of each record ──── refusal ────► refuse startup
   │ trust, exact commitments, limits and cycles, with no export lowered
   ▼
 one immutable snapshot for the life of the process
   │
   ▼
 the REPL service starts, and install! resolves Registry modules only here
```

### Refusals

A refused fill stops the node before the REPL service exists. The node logs
the error and exits with status 1. The eval RSpace stays unchanged. A failure
to compile or evaluate the fill program refuses startup. Each refusal in the
table below also names the URI of the refused pin.

| Condition | Error text |
| --- | --- |
| No published version, a deprecated version, or a publication that no request committed | `is not published, is deprecated, or is not committed in the eval registry` |
| A reply that is not a closed canonical value | `is not a closed canonical value` |
| A value that is not a Registry module record or a DDL `Module`, which includes a bare `module/1` value | `is not a registry module` |
| A Registry import that is not also pinned | `is not configured in F1R3LANG_REGISTRY_PINS` |
| A file import or a relative import | `is not a Registry reference` |
| An import cycle, a self-import, or an import of a module in a cycle | `contain an import cycle or depend on one` |
| A DDL `Module` that does not elaborate | `does not elaborate` |
| A failed Registry graph check, such as a stale dependency commitment | `cannot install by URI` |

Startup does not lower the exports of a record map. The installer lowers them
when `install!` runs. An export that does not lower refuses there with the
error code `InvalidCanonicalLanguage`, and no export of the module becomes
visible. A DDL `Module` pin is different: its elaboration at startup lowers
each export, so a failure refuses startup with `does not elaborate`.

### Snapshot rules

- Before the fill, each snapshot query refuses. The installer then reports
  `RegistryUnavailable`.
- A module lookup matches the exact URI string. It does not trim the string,
  fold case, or match version patterns. A miss gives `RegistryModuleNotFound`
  for install by URI and `InvalidSurfaceDdl` for an inline import.
- A language lookup finds no record. A named-language reference thus gives
  `RegistryLanguageNotFound`. Pins supply no named languages and no rights.
  Only the host policy grants rights.
- Trust means equality against the startup pin. A payload passes only if its
  signed payload bytes and its signatures are equal to those of the pin. This
  is not a signature check. Signer checks stay with Casper. A failure gives
  `RegistryTrustFailure`.
- The snapshot does not change after the fill. Later requests that publish,
  deprecate, or approve versions have no effect on it until the next start.

### Durability and deprecation

Each successful REPL request commits the eval RSpace (see
[Request contract](#request-contract)). A module that an earlier request
published is thus available to the next start.

If a request deprecates a pinned version, the next start refuses that pin with
`is not published`. This refusal is intentional. Approve the version again, or
remove the pin, before the restart.

### Modules with projection exports

A *projection* relates the terms of one category of a guest language to the
values of one host category, for example `Flag <~> host::Bool`. A language
with at least one projection has the canonical schema `language/4`. A Registry
module can export such a language. That module pins at startup and installs by
URI as any other module does.

The Registry graph check lowers no export. The installer lowers each export of
the module when `install!` runs. It binds each `language/4` export to the
compiled Rholang host profile, as it does for an inline module. If the host
profile is not available, `install!` refuses with `HostProfileUnavailable`.
Then no export of the module becomes visible.

The diagram shows install by URI of a pinned module `U` that exports a
`language/4` language. Each arrow to the right is a refusal with its error
code. The diagram leaves out the refusal of a malformed reference value.

```text
 install!({"mettail": "mettail-registry-module-ref/1", "uri": U}, *reply)
   │
   ▼
 snapshot lookup of U ──── miss ────► RegistryModuleNotFound
   │
   ▼
 trust check of U against its pin ──── refusal ────► RegistryTrustFailure
   │
   ▼
 Registry graph check of U and its dependencies ──── refusal ────► InvalidSurfaceDdl
   │ trust, exact commitments, limits and cycles, with no export lowered
   ▼
 installer: lower each export of U
   │   language/2 or language/3 ────► LanguageCoreV1
   │   language/4 ────► projected core, bound to the compiled host profile
   │   no host profile ────► HostProfileUnavailable
   │   an export that does not lower ────► InvalidCanonicalLanguage
   ▼
 one atomic batch: each export of U becomes visible, or none does
```

The Regex application module has three projections: `GuestBoolean`,
`CompletedBoolean` and `TerminalVerdict`. A public-route test publishes this
module, pins it at a restart, and installs it by URI. The test then observes
`nullable(a?)` through the `TerminalVerdict` projection.

### Limits

- A module cannot import a Registry module that has a `language/4` export.
  Elaboration lowers each imported export to `LanguageCoreV1`, and
  `LanguageCoreV1` has no projections. Thus a DDL `Module` pin with such an
  import refuses startup with `does not elaborate`. An inline import refuses
  with `InvalidSurfaceDdl`. Install the projected module itself by URI.
- Startup time increases with the number of pins. The fill makes one
  evaluation for all pins, and one elaboration and one graph check for each
  pin.

**CAUTION:** Restrict access to the REPL service when the node uses Registry
pins. Every REPL client publishes with the same placeholder key `00`. The
registry keeps the first publication of a version and refuses a second one.
Thus any REPL client can supply the content of a pinned URI before its first
publication. Casper signer checks do not apply to the REPL.

### Formal basis

The owner ruling for the pins (Q1-REVISIT, 2026-12-09) asks for a regression
property and no new Rocq model. The pins reuse these checked models of the
node and of MeTTaIL:

| Model and theorem | What it gives the pins |
| --- | --- |
| `formal/rocq/cost_accounted_rho/theories/LanguageProviderLifecycle.v`, `endpoint_configuration_exact` | Each endpoint of one provider owner uses the snapshot of that owner. The fill sets that snapshot once, so each `install!` call reads the same pinned view. |
| `formal/rocq/cost_accounted_rho/theories/EvalRegistryStartup.v`, `installed_registry_is_reused` and `installed_never_rebootstraps` | The step before the fill installs the versioned registry once and then reuses it at each start. |
| `formal/rocq/cost_accounted_rho/theories/PreparedProgramAdmission.v`, the wrapper laws at lines 469-503 | The REPL request wrapper still restores the RSpace after an error. The commit after a successful request does not change the abstract space of the model. |
| MeTTaIL `formal/rocq/runtime_grammar/theories/RegistryModuleClosure.v`, `closure_admitted` with its theorems, and `commit_batch` with `rejected_batch_publishes_no_prefix` and `prepared_batch_publishes_exactly_all_exports` | The Registry graph check is this closure, at install by URI and in the startup dry run. The closure checks trust, exact commitments, Registry-only edges, resource limits, and cycles. It has no export lowering. The installer then prepares every export and publishes all of them or none. The publication law is generic in the export, so it also covers `language/4` exports. |

The regression property is
`startup_pin_is_constant_under_later_registry_operations` in
`node/src/rust/api/repl_grpc_service/prepared_route_tests/registry_pin.rs`.
It applies random later Registry operations and checks that the snapshot stays
constant. The test `registry_pin_fill_leaves_the_eval_rspace_unchanged` checks
that the fill restores its soft checkpoint.

### Focused checks

The unit tests in `node/src/rust/runtime/registry_pin.rs` check the setting,
the fill program, the payload forms, the import order, the graph check, and the
snapshot rules. The public-route tests in
`node/src/rust/api/repl_grpc_service/prepared_route_tests/registry_pin.rs`
publish modules through the actual `Repl::eval` service, restart the node, and
install the pinned modules by URI. Two of these tests use modules with
`language/4` exports: a module with two Boolean projections, and the Regex
application module. A property test applies random later Registry operations
and checks that the snapshot stays constant. In MeTTaIL, the property
`registry_closure_matches_the_full_load_on_lowerable_graphs` checks that the
graph check keeps each refusal of the full Registry walk.

```sh
cargo +nightly-2026-09-03 test --locked -p node \
  --no-default-features --features mettail-frontend --lib \
  rust::runtime::registry_pin \
  -- --test-threads=1
cargo +nightly-2026-09-03 test --locked -p node \
  --no-default-features --features mettail-frontend --lib \
  rust::api::repl_grpc_service::prepared_route_tests::registry_pin \
  -- --nocapture --test-threads=1
```

## Deliberate boundaries

The installed-language service receives the immutable startup pin snapshot. It
resolves only the exact URIs that the operator pinned, and it does not read the
eval registry during an installation. Trust means equality against the startup
pin. It is not a signature check, and signer checks stay with Casper. The
in-Rholang publish/retrieve path above is distinct from this host snapshot
interface. Filesystem loading remains unavailable. No filesystem I/O
implementation is introduced.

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
| Registry pin fill | A node-generated trusted program, compiled by the legacy compiler under a reverted soft checkpoint. It is not admitted application source. |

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

The group also runs `public_lookahead_continues_a_returned_state` and
`public_zero_bound_returns_the_subject_trace`. These two tests use host
processes only.

The group also runs the three tests of `prepared_route_tests::multi_slot`.
They send two Regex FLTs in one subject and check that each order of the
two steps is a trace. They send one `Flag` FLT and one `Lamp` FLT and check
that each step has the owner of its own language. They also send a v4 grant
for a `Flag` FLT in a PathMap key, alone and beside a top-level slot.

The group also runs the five tests of `prepared_route_tests::lookahead_roster`.
They install a small `Flag` language and send subjects that hold its FLTs in
PathMap keys, map values and zipper cursors. The PathMaps come from a first
lookahead reply and from the PathMap methods `set` and `readZipperAt`, because
the public source has no PathMap literal. They check the inert result of a
complete set of owner bindings and the refusal of a partial set. They also
check the v1 refusal, and that a binding keeps a latent FLT inert. A host-only
subject with PathMaps and a zipper passes with no binding.

The group also runs the five tests of `prepared_route_tests::latent_activation`.
They install the Regex language and send latent FLTs. A binder outside the
payload binds the selector of each FLT, so the lowering writes its grant:

- `public_lookahead_activates_latent_flt_after_one_step` checks that the FLT
  in a receive body becomes a slot after the one step of `[1]`.
- `public_lookahead_new_body_flt_active_at_zero_bound` checks that the FLT in
  a `new` body is a slot of the saturated configuration of `[0]`.
- `public_lookahead_persistent_receive_one_slot_per_firing` checks that each
  firing of a persistent receive adds one slot.
- `public_lookahead_latent_body_host_part_runs` checks that the host part of
  the body runs beside the new slot.
- `public_lookahead_latent_flt_without_grant_fails` sends an FLT whose
  selector the payload binds. That selector gets no grant, so the step goes to
  `failure`.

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
`forkYes[0]` reports one trace. Both items of that trace are `forkYes`.
`forkYes[1]` reports two traces. One trace ends in `doneBool(yes)`.
The other trace still runs. It ends in the `CallNullable` term `nullable(a?)`.
The application sends the last state of each of these two traces again.
It uses a v2 `[*]` request with an explicit owner binding.
Each one-step trace, joined with its continuation, is one of the two `forkYes[*]` choice traces.
The mixed trace count equals half the combined lengths of those two guest traces.
This counts each possible position of the host COMM in each guest trace.

The other tests in this group check one-time preparation, unavailable-route
refusal, finite funding, rollback, clean subsequent requests, and the
[Registry startup pins](#registry-startup-pins). This focused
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
