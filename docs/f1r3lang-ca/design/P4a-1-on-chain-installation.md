# P4a-1: language installation on chain

Tranche P4a-1 of "f1r3lang on the cost-accounted line". Branch `f1r3lang-ca/P4a-1`, cut from `ca-canary` at eb8b1e146. The decision log of the tranche is [decisions/P4a-1.md](../decisions/P4a-1.md).

This record is a design proposal for Meredith to decide. It changes no node behaviour. Installation by deploy is consensus-visible: it adds state, a system process that every validator replays, and a new source parser on the path of [deploy admission](../../casper/GLOSSARY.md#deploy-admission) and [block validation](../../casper/GLOSSARY.md#block-validation).

## Rulings

Meredith ruled on three open questions on 2026-12-10, and completed the ruling on Q-8 on 2026-12-11. The rulings came through the manager session. Where a ruling and the text below disagree, the ruling applies.

| Question | Ruling | Effect on this record |
|---|---|---|
| Q-3, who may use an installed language | Option 1, for now: an installed language is public. | The capability name stays a function of the record (section 3.2). A second installation of one language stores nothing (section 3.3). The words "for now" keep option 2 available for a later release. |
| Q-7, the compiler | Option 2, decided before this record: audit the checked profile for `nightly-2026-02-09`. Session A does the audit. | The branch stays on the `ca-canary` compiler. Surprise S-1 is a dependency on Session A's result, not an open choice. |
| Q-8, the gate | A new protocol version is necessary (2026-12-10). It activates **only at a fresh genesis**. No activation on a running chain exists, so no stored receive is migrated in the first release (2026-12-11). | Option G-A is the gate. Options G-B and G-C are rejected. The parameters of section 3.7 are bound parameters of the genesis. The binary needs one source frontend for the new version, not two across an activation point. |

**Verification.** Every statement about existing code comes from reading source. No test and no build ran. Three trees were read:

- `ca-canary` at eb8b1e146. References to it are links.
- The reference branch `feature/f1r3lang-mettail-only` at 1b55b49cc. References to it have the form **[R: path, lines]**.
- `mettail-rust`, branch `feature/rholang-mettail-modules`, at dd3bc6cb9. References to it have the form **[M: path, lines]**.

[External references](#external-references) pins each tree. The fourth tree, the publications repository, is cited as **[P: path, lines]**.

## 1. The aim

Today a Theory is installed through an in-process `RholangLanguageRuntime`, on the standalone eval route only. The aim is installation by deploy on a shard: a deploy installs a language, every validator reaches the same state, and a later deploy uses the language.

## 2. What exists today

### 2.1 Installation on the reference branch

| # | Finding | Reference |
|---|---|---|
| A1 | Startup refuses when the node is not standalone. The message says that consensus source routes are not activated. | [R: `node/src/rust/runtime/f1r3lang.rs`, 156–162]; [R: `node/src/rust/runtime/setup.rs`, 110] |
| A2 | Signed deploys, exploratory deploys, the LSP route and incoming Casper peer packets are refused under the feature. | [R: `docs/node/f1r3lang-evaluation.md`, 169–175]; [R: `node/src/rust/runtime/f1r3lang.rs`, 164–178] |
| A3 | One `RholangLanguageRuntime` owns the installed-language capabilities for all services, and the matcher uses the same object. The node builds it once at startup, with an empty registry snapshot and a fixed inline policy. | [R: `docs/node/f1r3lang-evaluation.md`, 24–27]; [R: `node/src/rust/runtime/f1r3lang.rs`, 201–225 and 229–273] |
| A4 | Installation is a system process, `rho:mettail:install`, on a fixed channel. Its message is (specification, reply). The handler calls `install_all` and sends one reply. | [M: `rholang-runtime/src/language_install.rs`, 71 and 2819–2876] |
| A5 | The specification has four accepted forms: an inline declaration, an inline declaration with staged programs, a canonical map, and a registry reference. | [M: `rholang-runtime/src/language_install.rs`, 130–140 and 3617–3647] |
| A6 | The provider (installed table, capability directory, registrations) is host state outside RSpace. A checkpoint restore does not restore it. | [R: `docs/casper/theory/f1r3lang-language-provider-lifecycle.md`, 3–6 and 98–104] |
| A7 | The installed table belongs to the process. Its identifier comes from a process-wide counter, and a handle holds a seal that exists only in that process. | [M: `grammar-core/src/installed.rs`, 20, 153–162 and 1513–1524] |
| A8 | The value that Rholang code receives is a private name. Its bytes are a hash of the language fingerprint, the generation, the policy fingerprint and the rights. The process resolves the name through its capability directory. | [M: `rholang-runtime/src/language_install.rs`, 1683–1695, 1858–1882 and 2683–2708] |
| A9 | A repeated identical installation returns the same name. A revocation advances the generation. | [M: `rholang-runtime/src/language_install.rs`, 1688–1690 and 2331–2347] |
| A10 | The install process is not in the list of non-deterministic system processes. Replay therefore runs the handler again and does not use a recorded output. | [M: `rholang-runtime/src/language_install.rs`, 8594–8597]; [`system_processes.rs`](../../../rholang/src/rust/interpreter/system_processes.rs) lines 615–640 |
| A11 | The reply to a failed installation holds a code and a message text. One code, `InstallerTaskFailed`, carries the text of a task failure. | [M: `rholang-runtime/src/language_install.rs`, 2853–2866 and 3887–3894] |

### 2.2 Identity on the reference base

| # | Finding | Reference |
|---|---|---|
| B1 | The authority for a language is its canonical specification. The specification is lowered to a grammar core, and the core gives the language fingerprint. | [M: `mettail-elab/src/registry.rs`, 1–6 and 391–402] |
| B2 | A parser image is a derived, untrusted cache. It is accepted only after it is checked against the core. Its fingerprint covers the whole encoded image under the domain `mettail-parser-image/1`. The image names a compiler ABI and a Unicode version. | [M: `mettail-elab/src/registry.rs`, 4–6 and 30]; [M: `grammar-core/src/image.rs`, 60–88] |
| B3 | A semantic image is also an untrusted cache, keyed by the language fingerprint. It never enters the signed registry payload. | [M: `mettail-elab/src/registry.rs`, 398–401] |
| B4 | The compiler ABI is `mettail-rtn/5`, and the Unicode ABI is `unicode-regex-syntax-0.8`. | [M: `prattail/src/runtime_backend.rs`, 9–10] |
| B5 | The install policy has host grants, run-time limits, image limits, a maximum number of installed languages (default 1,024) and a capability ABI. Its fingerprint covers all of them. | [M: `rholang-runtime/src/language_install.rs`, 154–176 and 296–327] |
| B6 | An install candidate can be up to 128 MiB encoded. | [M: `rholang-runtime/src/language_install.rs`, 87] |
| B7 | **No logic image exists on this base.** A text search of `mettail-rust` at dd3bc6cb9 for "logic image" found nothing. The checker specification requires one: it is generated at installation, installed atomically with the parser and semantic artefacts, and is a pure function of the elaborated theory and its logic declaration. Its digest is an input of every verdict. | [P: `oslf/oslf-checker-spec.tex`, 202–204 and 403–406] |

### 2.3 The deploy path on `ca-canary`

| # | Finding | Reference |
|---|---|---|
| C1 | A deploy carries source text. The message has a `language` field, number 12. The Rust type of a deploy has no such field. | [`CasperMessage.proto`](../../../models/src/main/protobuf/CasperMessage.proto) lines 364–380; [`casper_message.rs`](../../../models/src/rust/casper/protocol/casper_message.rs) lines 1493–1515 |
| C2 | The source is parsed at admission. | [`block_admission.rs`](../../../casper/src/rust/engine/multi_parent_casper/block_admission.rs) lines 89–98; [`interpreter_util.rs`](../../../casper/src/rust/util/rholang/interpreter_util.rs) lines 53–55 |
| C3 | The source is parsed again when the cost-accounted executor classifies the envelope. | [`executor.rs`](../../../casper/src/rust/v6/executor.rs) lines 801–806 |
| C4 | The source is parsed again at each execution, in play and in replay. | [`interpreter.rs`](../../../rholang/src/rust/interpreter/interpreter.rs) lines 161–175 |
| C5 | The genesis contracts are compiled with the same compiler. | [`compile_rholang_source.rs`](../../../rholang/src/rust/build/compile_rholang_source.rs) lines 24–36 |
| C6 | All of these use the `rholang-parser` crate, pinned to rholang-rs 00708d1. The reference branch pins 02cef80 and overrides it with a local path. | [`Cargo.toml`](../../../Cargo.toml) line 86; [R: `Cargo.toml`, 84–99] |
| C7 | The stored bytes of a continuation come from the normalized term and enter the state hash. | [`serializers.rs`](../../../rspace++/src/rspace/serializers/serializers.rs) lines 39–50 |
| C8 | The supported protocol versions are 1 and 7. A shard moves to protocol 7 only with a fresh genesis. Protocol 7 has the approval state "Testing". | [`resource_policy.rs`](../../../casper/src/rust/v6/resource_policy.rs) lines 36–40 and 80–92 |
| C9 | A runtime takes extra system-process definitions at construction. | [`rho_runtime.rs`](../../../rholang/src/rust/interpreter/rho_runtime.rs) lines 1509–1515 and 1573 |
| C10 | The versioned registry exists on `ca-canary`, with the public entry `rho:registry:1.0.0`. | [`registry_bootstrap.rs`](../../../rholang/src/rust/interpreter/registry/registry_bootstrap.rs) lines 16–18; [`versioned_urn.rs`](../../../rholang/src/rust/interpreter/registry/versioned_urn.rs) line 7 |
| C11 | A replay runtime is reset to the pre-state root of each block that it validates. | [`replay_rspace.rs`](../../../rspace++/src/rspace/replay_rspace.rs) lines 182–186 |

**Consequences.** C2 to C7 give the statement in the task: two parser revisions that normalize one source differently give two state roots. A6, A7 and C11 give the central problem: the set of installed languages is a property of a process today, and it must become a property of a state root.

## 3. The design

### 3.1 Principle

**The state is the authority. The process holds only caches.**

- What a validator may use at a state root is decided by records in the tuple space at that root.
- The compiled artefacts (parser, semantic and logic images, and the objects built from them) stay in the process, in a cache keyed by content. A cache entry gives no authority.
- Every decision that a validator replays is a function of the deploy, the state at the root, and [shard parameters](../../Glossary.md#shard-parameter).

This inverts one rule of the reference base, where a fingerprint is never authority and the handle is a sealed object of the process (A7, A8). On chain, a sealed object of one process cannot be authority, because another validator does not have it.

### 3.2 Where an installed language lives, and what is hashed

**Proposal.** One *language record* for each installed language, stored as a datum in the tuple space on a channel that user code cannot name. The channel is derived from the language fingerprint.

| Field | Content | Why |
|---|---|---|
| Schema | Version of the record format | Later changes |
| Specification | The canonical specification value (B1) | The authority. Every artefact is derived from it. |
| Language fingerprint | Hash of the grammar core (B1) | The key. A validator recomputes it and compares. |
| Parser image digest | The fingerprint of B2, with the compiler ABI and Unicode ABI that it names | A validator whose generator gives another image fails at the install, not at first use. |
| Semantic image digest | The digest of the semantic image (B3) | The same reason |
| Logic image digest | The digest of the logic image (B7) | The checker's verdict is a function of it. P4b-1 needs it in the key of a reusable verdict. |
| Rights | The rights granted at installation | The capability name of A8 is a function of them. |
| Generation | The generation of A9 | The same reason |

**What is hashed.** The record is a stored datum, so its bytes enter the history and the state root (C7 shows the same path for continuations; data use [`serializers.rs`](../../../rspace++/src/rspace/serializers/serializers.rs) lines 18–26). The specification and the three digests are therefore under the state root. The images are not in the state. They are derived data (B2, B3), and a validator can generate them again from the specification.

**The capability name.** The name of A8 is a function of the fingerprint, the generation, the policy fingerprint and the rights. With the record in the state and the policy a shard parameter, a validator can compute the name again from the record. The capability directory of the process becomes a cache that is filled from the state.

### 3.3 How a deploy installs a language

1. The deploy declares a Module or a Theory inline, or holds a canonical specification, and sends (specification, reply) to `rho:mettail:install` (A4).
2. The handler admits the candidate under limits that are shard parameters (B5, B6).
3. The handler lowers the specification, computes the fingerprint, and generates the parser, semantic and logic images under the same limits.
4. If no record exists for the fingerprint, the handler stores the record of section 3.2. If an equal record exists, the handler stores nothing (A9).
5. The handler sends one reply: the capability name, or an error code. The record and the reply are one atomic effect of the [atomic COMM](../../Glossary.md#atomic-comm) on the install channel.

A registry reference (A5) needs a registry snapshot. On chain the snapshot must be the versioned registry at the current state root (C10), not the empty snapshot of A3.

### 3.4 How a later deploy names the language

| Way | How | Note |
|---|---|---|
| Same deploy | The reply of the installation | Works today on the eval route. |
| **Later deploy, recommended** | The installer publishes the specification value, or the capability name, in the versioned registry under a `rho:lib` URI and a version. The later deploy reads it at run time. With a specification, it calls `rho:mettail:install` again and gets the same name, and nothing is stored (A9). | The evaluation document describes this publish, retrieve and install sequence [R: `docs/node/f1r3lang-evaluation.md`, 155–159]. |
| Inline again | The later deploy repeats the declaration. | Correct, but each deploy carries the whole theory. |

**Naming never happens at parse time.** Foreign-language text stays structural in the normalized term and is parsed only when its handle is available [R: `docs/design/f1r3lang-frontend.md`, 240–243]. The normalized term of a deploy therefore does not depend on the state. This property must be kept: admission (C2) has no state root to read.

### 3.5 What replay must reproduce

Replay runs the install handler again (A10). The handler must therefore be a function of its message, the state at the root, and shard parameters.

| # | Replay must reproduce | What must change from the reference base |
|---|---|---|
| R1 | The COMM on the install channel and the bytes of the reply | The reply must hold no text that can differ between builds or runs. Use the error code only. `InstallerTaskFailed` must not reach the state (A11). |
| R2 | The bytes of the language record | New (section 3.2). |
| R3 | The same decision to accept or refuse | Every limit is a count and a shard parameter. No decision depends on time, memory, or the content of a cache. |
| R4 | The same three image digests | The generators must be deterministic for one compiler ABI (B4). The record lets a validator detect a difference at the install. |
| R5 | The set of usable languages at the block's pre-state | A use of a capability name reads the record at the current root. A language that the process cached for another branch gives no authority (A6, C11). |
| R6 | The same capability name | The policy fingerprint (B5) becomes a shard parameter. The generation is in the record. |
| R7 | The same behaviour of the services that use a language (parse, construct, pattern, reduce, observe) | Each is a system process that replay runs again. The same rule applies: state and parameters only. This tranche did not read their handlers. |

Two things are deliberately **not** reproduced: the content of the process cache, and whether an image came from the cache or was generated. The receipt of the reference base records the cache disposition [M: `rholang-runtime/src/language_install.rs`, 330–337]; the reply does not contain it [M: `rholang-runtime/src/language_install.rs`, 3805–3807 and 3836–3841]. This must stay so.

### 3.6 The generated parser on the admission path

**Proposal.** One source frontend for each protocol version, chosen by the version of the block, and used at every site of C2 to C5.

- The reference branch already has the seam: `ProgramFrontend`, `prepare_program` and `evaluate_prepared` [R: `docs/design/f1r3lang-frontend.md`, 147–191]. The eval route calls the generated entry `Proc::parse_via_wpda` through it [R: `docs/node/f1r3lang-evaluation.md`, 16–22].
- The prepared-admission proof covers the host handoff only: one preparation, the budget reset, one reducer call, and the error classes. It does not cover a parser, a language theory, replay or the complete node [R: `docs/casper/theory/f1r3lang-prepared-admission.md`, 3–22]. The deploy path needs its own evidence.
- Under the f1r3lang protocol version, the generated parser is the only parser for deploy source. The frontend contract forbids a silent fallback to the legacy parser [R: `docs/design/f1r3lang-frontend.md`, 332–335].
- The proposer prepares a deploy once at admission and reuses the artefact for classification and execution. Today the source is parsed three times (C2, C3, C4).
- **The parser identity is a bound shard parameter.** It is the tuple (fingerprint of the generated Rholang grammar, compiler ABI, Unicode ABI, revision of the lowering code). The genesis records it. A node whose build has another identity refuses to start on the shard. This makes the parser revision a [validation-critical setting](../../Glossary.md#validation-critical-setting) with [parameter class](../../Glossary.md#parameter-class) "bound", not a property of a Cargo pin that operators must align by hand.
- The genesis contracts (C5) are compiled by the same frontend, so the genesis state root follows from the same identity.

Two risks need evidence before activation:

- **Equivalence.** The reference branch states that its baseline tests do not establish parser equivalence [R: `docs/design/f1r3lang-frontend.md`, 16–18]. At a fresh genesis no old block is replayed, so equivalence with the legacy parser is not a consensus requirement. It is a requirement for every existing contract source, the genesis contracts first.
- **Election.** The generated parser applies "elected-source semantics" to an ambiguous source, and a successful parse is not a claim of a unique derivation [R: `docs/node/f1r3lang-evaluation.md`, 16–22]. On the deploy path the election decides the normalized bytes. It must be a function of the source and the parser identity only.

### 3.7 The protocol-version gate

| Option | Content | Assessment |
|---|---|---|
| **G-A, ruled** | A new protocol version: protocol 7 plus f1r3lang. A shard gets it at a fresh genesis. | Fits the existing rule that a shard changes protocol only at a fresh genesis (C8). The parser identity, the install policy and the checker budget are bound parameters of that genesis. |
| G-B | A new protocol version that a running shard adopts at an [activation point](../../Glossary.md#activation-point), through a governed parameter. | **Rejected by the ruling of 2026-12-11.** It would allow activation on a running shard, and would need the parameter-change machinery and two parsers in one binary across the activation point. |
| G-C | A build feature only, as on the reference branch [R: `node/Cargo.toml`, 9]. | **Rejected by the ruling on Q-8.** Two validators with different builds judge one block differently. |

The rulings on Q-8 fix the gate as G-A. The gate has four effects:

1. `check_protocol_version` accepts the new version.
2. The source frontend of section 3.6 is chosen by the block's version.
3. The `rho:mettail:*` system processes are registered only for the new version (C9).
4. The genesis holds the parameters as bound parameters: parser identity, install policy fingerprint, image limits, candidate size limit, checker budget.

### 3.8 Who pays for installation

Under the membrane model the deploy runs inside its own membrane `s`.

| Cost | Payer | Basis |
|---|---|---|
| The COMM on the install channel | `s` of the installing deploy | Protocol 7 charges one phlo for each COMM surface ([`13-cost-model.md`](../../rholang/13-cost-model.md) line 46). |
| The stored bytes of the language record | `s` of the installing deploy, as the party that leaves the datum in the space | The storage rule charges what a run leaves in the space ([`charging_rspace.rs`](../../../rholang/src/rust/interpreter/storage/charging_rspace.rs) lines 193–202). |
| The reply and what the deploy does with it | `s` | Ordinary execution |
| Generation of the three images | **Nobody**, on the reference base | Preparation has no work budget: the cost model meters only COMMs and stored bytes, and the same rule was extended to f1r3lang [R: `docs/design/f1r3lang-frontend.md`, 203–205]; [R: `docs/node/f1r3lang-evaluation.md`, 61–65]. |
| A second installation of the same language | `s` of the second deploy pays its COMM. No bytes are stored. | Section 3.3, step 4 |
| Generation on a validator with a cold cache | The validator | Bounded by the limits of the installation |

**Recommendation.** Keep this for the first release: the installer pays for the COMM and for the bytes of the record, and the image limits bound the unmetered work. Open question Q-9 gives the alternatives. The question is sharper than it was, because M-5 now charges a tier-M check for each step it explores. Generation is the one large piece of host work on this path with no payer.

## 4. Open questions

| # | Question | Options | Recommendation |
|---|---|---|---|
| Q-1 | **Where does the record live?** | (1) A datum on a channel derived from the fingerprint. (2) A value in the versioned registry. (3) A key space of its own in the history, outside the tuple space. | (1). It needs no new storage, the state root covers it, and state sync carries it. (2) mixes a name service with authority. (3) needs a new hashed structure. |
| Q-2 | **Are the images in the state?** | (1) Digests only. (2) Images too. | (1). Images are derived caches (B2, B3). (2) makes the state large, and makes the encoded image bytes consensus data. |
| Q-3 | **Who may use an installed language?** The capability name is a function of values that are public once the record exists (A8). Any deploy that holds the specification can install it again and get the name. | (1) Accept: an installed language is public. (2) Derive the name from the installer's random state as well, so that only the installer and those it gives the name to can use the language. | **Ruled 2026-12-10: (1), for now.** |
| Q-4 | **Revocation.** The reference base can revoke by capability name, and that advances the generation (A9). | (1) No revocation on chain in the first release. (2) Revocation by a deploy that holds a revocation capability, recorded in the language record. | (1). |
| Q-5 | **The install policy.** The inline policy is fixed in node code today (A3). | (1) Bound parameters at genesis. (2) Governed parameters. | (1). The ruling on Q-8 makes this the only form available in the first release: no governed change on a running chain exists. |
| Q-6 | **Which parser reads deploy source?** | (1) The generated parser only. (2) Two parsers, chosen by the deploy's `language` field (C1). (3) The legacy parser, extended with Module and Theory syntax. | (1). With the ruling on Q-8 no old block is replayed under the new version, so one parser is sufficient. (2) needs the field in the Rust type and in the signed bytes. This tranche did not establish whether the signature covers the field. |
| Q-7 | **The compiler.** See S-1. | (1) Move the branch to the audited compiler. (2) Audit the profile for the `ca-canary` compiler. (3) Accept the refusals. | **Decided: (2).** Session A audits the profile for `nightly-2026-02-09`. |
| Q-8 | **The gate.** | G-A, G-B, G-C (section 3.7) | **Ruled: G-A.** A new protocol version (2026-12-10) that activates only at a fresh genesis (2026-12-11). |
| Q-9 | **Payment for generation.** | (1) No charge; limits only. (2) A fee that is a function of the image sizes, charged to `s`. (3) A deposit, returned at revocation. | (1) for the first release. Decide (2) together with the charging rule for tier-M checks. |
| Q-10 | **Error replies.** | (1) Code only on chain. (2) Code and text, with the text fixed by the protocol version. | (1). |
| Q-11 | **Merge.** Two branches can install the same language. Each stores an equal record on the same channel. The merged state then holds the record twice unless the merge treats it as one. A global count of installed languages (B5) is a second problem: every installation writes it, so any two installations conflict. | (1) The handler reads the record with a peek and tolerates duplicates, and the limit on the number of languages is removed on chain. (2) A merge rule for the record channel. | (1). This tranche did not read the merge code for this case. |
| Q-12 | **Sizes.** A candidate can be 128 MiB (B6). This tranche did not find a limit on the size of a deploy's source on `ca-canary`. | A bound parameter for the candidate size, well below the block size limit. | Set it with the image limits. |
| Q-13 | **Cold start.** A node that syncs the state has the records and no images. | (1) Generate at first use. (2) Generate at startup for every record. | (1). The cost was not measured. |
| Q-14 | **The services that use a language** (R7). | — | **Read on 2026-12-10.** The report is [P4a-1-q14-service-handlers.md](P4a-1-q14-service-handlers.md). No service meets section 3.5 today. The pattern service needs a decision of its own (D-1 of the report). |

## 5. Surprises

- **S-1. The compiler pin conflicts with the checked profile.** The MeTTaIL runtime enables its checked native-operation profile only for one exact compiler commit, 2e2b193f, which is `nightly-2026-09-03` [M: `runtime/build.rs`, 36–46]; [R: `docs/node/f1r3lang-evaluation.md`, 74–81]. The reference branch pins that compiler [R: `rust-toolchain.toml`]. `ca-canary` pins `nightly-2026-02-09` ([`rust-toolchain.toml`](../../../rust-toolchain.toml)), and the decision of 2026-12-10 keeps it. With another compiler the feature compiles, and checked preparation refuses profile-dependent operations with `UnsupportedProfile` [M: `runtime/src/checked_cmp.rs`, 234]; [M: `runtime/src/hashbag.rs`, 237, 628 and 657]. On a shard, such a refusal is also a consensus fact: all validators must refuse alike.
- **S-2. The reference branch does not build from pins.** It depends on `mettail-rust` and on rholang-rs through local paths [R: `node/Cargo.toml`, 20]; [R: `Cargo.toml`, 91–99]. A shard build needs revisions.
- **S-3. Text from the host reaches the reply** (A11). On the eval route this is harmless. On chain it would put the wording of an error message, and in one case the text of a task failure, into the state.
- **S-4. The capability name is not a secret** (A8, Q-3). The reference base relies on the sealed handle of the process for authority. On chain that seal is gone, and what remains is a name that anyone can compute who has the record.
- **S-5. The `language` field of a deploy is not carried by the Rust type** (C1).
- **S-6. No logic image exists yet** (B7). Section 3.2 gives it a place in the record, but the generator is the work of another tranche.

## External references

```yaml cross-reference
reference:
  purpose: current
  key: R
  repository: https://github.com/F1R3FLY-io/f1r3node-rust
  revision: 1b55b49ccbb9e9bf946999e1b7e7a2d7cce825e3
  branch: feature/f1r3lang-mettail-only
  paths:
    - docs/design/f1r3lang-frontend.md
    - docs/node/f1r3lang-evaluation.md
    - docs/casper/theory/f1r3lang-prepared-admission.md
    - docs/casper/theory/f1r3lang-language-provider-lifecycle.md
    - node/src/rust/runtime/f1r3lang.rs
    - node/src/rust/runtime/setup.rs
    - node/Cargo.toml
    - Cargo.toml
    - rust-toolchain.toml
  url: https://github.com/F1R3FLY-io/f1r3node-rust/tree/1b55b49ccbb9e9bf946999e1b7e7a2d7cce825e3
```

```yaml cross-reference
reference:
  purpose: current
  key: M
  repository: https://github.com/F1R3FLY-io/mettail-rust
  revision: dd3bc6cb93d3fad08a925104017cd64600880455
  branch: feature/rholang-mettail-modules
  paths:
    - rholang-runtime/src/language_install.rs
    - grammar-core/src/installed.rs
    - grammar-core/src/image.rs
    - mettail-elab/src/registry.rs
    - prattail/src/runtime_backend.rs
    - runtime/build.rs
    - runtime/src/checked_cmp.rs
    - runtime/src/hashbag.rs
  url: https://github.com/F1R3FLY-io/mettail-rust/tree/dd3bc6cb93d3fad08a925104017cd64600880455
```

```yaml cross-reference
reference:
  purpose: current
  key: P
  repository: https://github.com/F1R3FLY-io/publications
  revision: f3c7bf4c9b34b24e1e53c4a07498936c153a6600
  path: oslf/oslf-checker-spec.tex
  url: https://github.com/F1R3FLY-io/publications/blob/f3c7bf4c9b34b24e1e53c4a07498936c153a6600/oslf/oslf-checker-spec.tex
```
