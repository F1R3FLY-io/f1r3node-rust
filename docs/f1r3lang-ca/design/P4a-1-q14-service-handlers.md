# P4a-1, question Q-14: the services that use an installed language

Follow-up to tranche P4a-1 of "f1r3lang on the cost-accounted line". Branch `f1r3lang-ca/P4a-1`. It answers open question Q-14 of the [installation record](P4a-1-on-chain-installation.md).

This record is a reading report with proposals for Meredith to decide. It changes no node behaviour.

## Rulings

Meredith accepted D-1 to D-5 of [section 6](#6-decisions-needed) as recommended, on 2026-12-11. The rulings came through the manager session.

| Decision | Ruling |
|---|---|
| D-1 | A prepared pattern lives in a pattern record in the tuple space. The table of the process is a cache. |
| D-2 | A pattern name with no record at the root means "no match". |
| D-3 | A condition of the host stops the validator. It never reaches a reply. |
| D-4 | The theorem-channel services are not registered on chain in the first release. |
| D-5 | An error reply holds a numeric error code only. |

The list of [section 7](#7-the-changes-that-follow) is therefore the work list for the implementing tranche.

Meredith also ruled on 2026-12-11 that the new protocol version activates only at a fresh genesis. No receive with a pattern name of the old, process-held form exists on such a chain, so the pattern record of D-1 needs no migration.

**Verification.** Every statement about existing code comes from reading `mettail-rust`, branch `feature/rholang-mettail-modules`, at dd3bc6cb9. References have the form **[M: path, lines]** and are pinned in [External references](#external-references). No test and no build ran. The record read the handlers and the methods that they call directly. It did not read the parser, the reduction kernel or the reflection code beneath them. Section 5 lists what that leaves open.

## 1. Summary

The installation record requires that replay runs each service again, and that each result is a function of the message, the state at the root, and [shard parameters](../../Glossary.md#shard-parameter) (section 3.5, R7). This record checks each handler against that rule.

- **No service meets the rule today.** Every service finds its language through the capability directory of the process.
- **One service is worse than the others.** The pattern service keeps the prepared pattern in the process and returns only a hash. A receive in the tuple space then refers to data that exists in one process. A validator that does not have the data does not match the receive, and raises no error.
- **The reduce and observe services are the closest to the rule.** Their replies hold numeric codes and work counts, with no text. Three of the codes report a condition of the host, not a property of the request.
- **Four more services are registered with the same surface** and were not in the list of Q-14: the theorem-channel services. They keep counters and tables in the process.

## 2. The services

The surface is built in one place. It registers install, parse, construct and pattern, then the theorem-channel services, then the semantic services [M: `rholang-runtime/src/language_install.rs`, 2961–2984].

| Service | URN | Handler |
|---|---|---|
| Parse | `rho:mettail:parse` | [M: `rholang-runtime/src/language_install.rs`, 2887–2940] |
| Construct | `rho:mettail:flt:construct` | [M: `rholang-runtime/src/language_install.rs`, 2991–3058] |
| Pattern | `rho:mettail:flt:pattern` | [M: `rholang-runtime/src/language_install.rs`, 3063–3125] |
| Reduce, observe | `rho:mettail:flt:reduce`, `rho:mettail:flt:observe` | [M: `rholang-runtime/src/semantic_service/wire.rs`, 18–19 and 466–510] |
| Observe relation | `rho:mettail:flt:observe-relation` | [M: `rholang-runtime/src/semantic_service/wire.rs`, 21 and 512–555] |
| Display | `rho:mettail:flt:display` | [M: `rholang-runtime/src/semantic_service/wire.rs`, 22 and 557–600] |
| Theorem channel: open, prepare, commit, revoke | `rho:mettail:theorem-channel:*` | [M: `rholang-runtime/src/theorem_channel.rs`, 377–380 and 774–963] |

## 3. The criteria

| # | Criterion | Source in the installation record |
|---|---|---|
| K1 | Authority comes from the state at the current root. | Sections 3.1 and 3.5, R5 |
| K2 | The state refers to no data that only a process holds. | Section 3.1 |
| K3 | The bytes of a reply hold no text of the host and report no condition of the host. | Section 3.5, R1 |
| K4 | Every limit is a count and a shard parameter. | Section 3.5, R3 |
| K5 | The result does not depend on time, on cancellation, or on the content of a cache. | Section 3.5, R3 and the paragraph after the table |

## 4. Findings

### 4.1 All services: the language is found in the process (K1)

Each service calls `resolve`, which reads the private name from the request and looks it up in the capability directory of the process. An unknown name is the error `UnknownHandle` [M: `rholang-runtime/src/language_install.rs`, 1928–1947]. The directory is a field of the runtime object, and the code calls it a process-local authority directory [M: `rholang-runtime/src/language_install.rs`, 1676–1695].

On a shard, a validator that replays a block on a root where it did not itself run the installation has no entry. This is the problem that the installation record solves for installation. The same solution applies here: `resolve` reads the language record at the current root, and the directory becomes a cache.

### 4.2 The pattern service: state that refers to process data (K2)

| # | Finding | Reference |
|---|---|---|
| P1 | `prepare_pattern` parses the pattern, compiles a capture plan, and inserts the result in a table of the process. | [M: `rholang-runtime/src/language_install.rs`, 2159–2298] |
| P2 | It returns a private name. The bytes of the name are a hash of the language name, the language fingerprint, the pieces, the holes and the category. The pieces cannot be found again from the hash. | [M: `rholang-runtime/src/language_install.rs`, 2267–2273, 2299 and 2613–2629] |
| P3 | The name goes into the pattern of a receive, and the receive is stored in the tuple space. | [M: `rholang-runtime/src/language_install.rs`, 3061–3062 and 2714–2722] |
| P4 | When the matcher meets such a pattern, it looks the name up in the table of the process. If the lookup fails, the matcher returns "no match". It raises no error. | [M: `rholang-runtime/src/guard_par_substrate.rs`, 1194–1207]; [M: `rholang-runtime/src/language_install.rs`, 2302–2328] |

**Consequence.** After a restart, on a node that synced the state, and on a validator that replays on another branch, the receive is in the state and its pattern is not in the process. That node finds no match where the proposer found one. Under the replay rules of the [P4b-1 record](https://github.com/F1R3FLY-io/f1r3node-rust/blob/f1r3lang-ca/P4b-1/docs/f1r3lang-ca/decisions/P4b-1.md) the recorded COMM then stays unused and the block fails. In play, the node silently does not fire the receive.

This is the most serious finding of this record. It needs a decision (section 6, D-1).

### 4.3 Reply bytes (K3)

| Service | What the reply holds | Assessment |
|---|---|---|
| Parse, success | A closed map: status, code, number of alternatives, byte offset, depth [M: `rholang-runtime/src/language_install.rs`, 3809–3830]. The codes are fixed names for rejections and for counted limits [M: `rholang-runtime/src/language_install.rs`, 1711–1750]. | Meets K3. |
| Parse, failure | A code **and the text of the error** [M: `rholang-runtime/src/language_install.rs`, 2927–2929]. A failed worker task gives the code `ParserTaskFailed` with the text of the task failure [M: `rholang-runtime/src/language_install.rs`, 2931]. | Fails K3. The same defect as surprise S-3 of the installation record. |
| Construct, pattern | Success: the constructed term, or the pattern name. Failure: the call aborts with an interpreter error that holds text [M: `rholang-runtime/src/language_install.rs`, 3036–3053 and 3107–3124]. | No reply on failure. This record did not establish whether the text of a deploy's error enters a block (section 5). |
| Reduce, observe, relation, display | Numeric codes in named domains, and the work used [M: `rholang-runtime/src/semantic_service/wire.rs`, 122–145 and 335–462]. A failed worker aborts the call with a fixed text [M: `rholang-runtime/src/semantic_service/wire.rs`, 495–505]. | Meets K3 for the form. Fails for three codes: see below. |
| Theorem channel | A code and the text of the error; `TheoremWorkerFailed` with the text of the task failure [M: `rholang-runtime/src/theorem_channel.rs`, 817–818 and 1234–1236]. | Fails K3. |

**Codes that report the host.** The semantic services turn these conditions into reply codes:

- an allocation failure [M: `rholang-runtime/src/semantic_service/wire.rs`, 348, 366 and 417–422];
- a poisoned lock, and an unavailable host profile [M: `rholang-runtime/src/semantic_service/wire.rs`, 397–398];
- a missing semantic image [M: `rholang-runtime/src/semantic_service/wire.rs`, 380].

On one validator the request succeeds, and on another, short of memory, the reply is "undetermined". Both replies are valid data, so the two validators reach two states. On chain, a condition of the host must stop the validator. It must not become a reply. A missing semantic image is a cache miss under the installation design, and the validator must generate the image.

### 4.4 Limits (K4)

- Construct takes its work and payload limits from the install policy [M: `rholang-runtime/src/language_install.rs`, 2013–2021]. Construct and pattern take the limit on captures from the same policy [M: `rholang-runtime/src/language_install.rs`, 2044 and 2180].
- The semantic services take the host limits from the policy and apply the smaller of the host limit and the limit in the request [M: `rholang-runtime/src/semantic_service/wire.rs`, 65 and 77–82].
- The parse service reports exhaustion with a name for each counted limit [M: `rholang-runtime/src/language_install.rs`, 1736–1750].

All limits are counts, and all come from the install policy. They meet K4 when the policy is a shard parameter, which question Q-5 of the installation record already proposes. The policy fingerprint covers these limits [M: `rholang-runtime/src/language_install.rs`, 296–327].

### 4.5 Time, cancellation and caches (K5)

- No handler that was read uses a clock. Each one passes a cancellation function that always answers "no" [M: `rholang-runtime/src/language_install.rs`, 2015]; [M: `rholang-runtime/src/semantic_service/wire.rs`, 489–493, 538 and 583].
- The handlers ignore the replay flag and the recorded output of the call [M: `rholang-runtime/src/language_install.rs`, 2905, 3009 and 3081]; [M: `rholang-runtime/src/semantic_service/wire.rs`, 484, 532 and 577]. Replay therefore runs each handler again, as the installation record assumes.
- The parse and pattern services pass a host object to the parser [M: `rholang-runtime/src/language_install.rs`, 1981–1983, 2093 and 2211–2220]. The host trait allows a host with state [M: `grammar-core/src/runtime.rs`, 205–213]. The host of a shard node must be the deterministic one.
- The semantic reply reports the work used [M: `rholang-runtime/src/semantic_service/wire.rs`, 122–145]. The work count is therefore consensus data. It must be the same whether an image came from a cache or was generated. This record did not read the kernel that counts it.

### 4.6 The theorem-channel services

They were not in the list of Q-14. They are registered with the same surface (section 2), and they keep in the process: a counter for channels, a counter for transactions, and two tables [M: `rholang-runtime/src/theorem_channel.rs`, 428–444]. The code calls the service a process-local capability router [M: `rholang-runtime/src/theorem_channel.rs`, 435–437]. They fail K1, K2 and K3. They need the redesign that installation needs, or they stay off the chain in the first release (section 6, D-4).

### 4.7 The matcher

The `where` condition of an installed language is decided in the matcher through the language runtime of the process [M: `rholang-runtime/src/guard_par_substrate.rs`, 1180–1190]. The matcher is not a service, and its charging rule is the subject of P4b-1. It has the dependency of section 4.1: it needs the language at the current root.

## 5. What this record did not establish

| # | Open point | Why it matters |
|---|---|---|
| U-1 | Whether the parser, the reduction kernel and the reflection code are deterministic for one compiler ABI, and whether their work counts are logical counts. | K5. The reply of a semantic service holds the count. |
| U-2 | Whether the text of an interpreter error from an aborted system process enters a block on `ca-canary`. | K3 for construct and pattern. |
| U-3 | What a deploy sees when a service aborts: this record did not trace the abort through the reducer. | The same |
| U-4 | The display service beyond its handler. | Its reply may hold rendered text. Rendered text of a term is consensus data if it reaches the state. |

## 6. Decisions needed

| # | Decision | Options | Recommendation |
|---|---|---|---|
| D-1 | **Where a prepared pattern lives** (section 4.2). | (1) A *pattern record* in the tuple space, keyed by the pattern name, that holds the language fingerprint, the pieces, the holes and the category. The table of the process becomes a cache that is filled from the record. (2) The receive pattern holds the pieces, the holes and the category itself, with no name. (3) Keep the process table. | (1). It is the design of the language record, applied again. The record is addressed by content, so two equal preparations store one thing, and question Q-11 of the installation record covers its merge. (2) is cleaner and changes the bytes of every such pattern. (3) cannot work on a shard. **Ruled 2026-12-11: (1).** |
| D-2 | **What an unknown pattern name does in the matcher** (P4). | (1) After D-1, a name with no record at the root is "no match". (2) It is an error that fails the deploy. | (1), once the record is the authority. Today's silent "no match" is only wrong because the table is local. **Ruled 2026-12-11: (1).** |
| D-3 | **Conditions of the host** (section 4.3). | (1) They stop the validator and never reach a reply. (2) Keep the codes. | (1). The codes for allocation failure, poisoned lock, unavailable profile and missing image leave the on-chain reply format. **Ruled 2026-12-11: (1).** |
| D-4 | **The theorem-channel services** (section 4.6). | (1) Not registered on chain in the first release. (2) Redesign them with the state as authority. | (1). They are outside the aim of this project as stated: Theory and Module declarations, `where` clauses, and the checker. **Ruled 2026-12-11: (1).** |
| D-5 | **Error text** in parse replies (section 4.3). | As question Q-10 of the installation record | Code only. **Ruled 2026-12-11: a numeric code only.** |

## 7. The changes that follow

The recommendations are accepted (see Rulings). The implementing tranche has this list:

1. One `resolve` that reads the language record at the current root, for every service and for the matcher (4.1, 4.7).
2. A pattern record, written by the pattern service and read by the matcher (D-1).
3. Reply formats with codes only, and no code for a condition of the host (D-3, D-5).
4. The semantic limits and the capture limit as bound parameters, under the policy fingerprint (4.4).
5. A fixed, deterministic host object for the shard (4.5).
6. The theorem-channel definitions left out of the on-chain surface (D-4).
7. Evidence for U-1 to U-4 before activation.

## External references

```yaml cross-reference
reference:
  purpose: current
  key: M
  repository: https://github.com/F1R3FLY-io/mettail-rust
  revision: dd3bc6cb93d3fad08a925104017cd64600880455
  branch: feature/rholang-mettail-modules
  paths:
    - rholang-runtime/src/language_install.rs
    - rholang-runtime/src/semantic_service/wire.rs
    - rholang-runtime/src/theorem_channel.rs
    - rholang-runtime/src/guard_par_substrate.rs
    - grammar-core/src/runtime.rs
  url: https://github.com/F1R3FLY-io/mettail-rust/tree/dd3bc6cb93d3fad08a925104017cd64600880455
```

```yaml cross-reference
reference:
  purpose: current
  repository: https://github.com/F1R3FLY-io/f1r3node-rust
  branch: f1r3lang-ca/P4b-1
  path: docs/f1r3lang-ca/decisions/P4b-1.md
  url: https://github.com/F1R3FLY-io/f1r3node-rust/blob/f1r3lang-ca/P4b-1/docs/f1r3lang-ca/decisions/P4b-1.md
```
