# The recording format of a protocol-6 run

**Status.** Implemented in step 5 of the `ca-canary` merge of 2026-11-25.
[DR-139](../cost-accounting-decision-records.md#dr-139--the-ca-canary-merge-of-2026-11-25-runs-gregs-protocol-6-pipeline-with-the-branchs-cost-accounting)
records the decision, items 14, 16, 21, 23 and 25. Where this page and the
record differ, the record governs.

**Scope.** This page describes the record of a protocol-6 block and the
evidence of each run. The evidence is the budget recording of version 5 and the
operation journal of version 4. The page also covers the owner table and the
evidence limits. The meter that writes
them is the subject of
[The execution meter of protocol 6](protocol-6-execution-meter.md). The
firing fields of an attempt are the subject of
[The declared limit of a firing](firing-declared-limit.md#the-record-of-a-firing-item-11).

**Sources.** The decision records
[DR-129](../cost-accounting-decision-records.md#dr-129--play-picks-at-random-again-and-replay-keeps-the-canonical-order-m34),
[DR-132](../cost-accounting-decision-records.md#dr-132--the-deterministic-scheduler-returns-to-devs-racing-evaluation-and-native-replay-finds-each-recorded-operation-by-its-source)
and
[DR-135](../cost-accounting-decision-records.md#dr-135--owners-fund-their-stored-processes-at-their-own-signed-price-g3).
The format of retries and occurrences is in
[Observed funding outcome](observed-funding-outcome.md).

## Why a run records its evidence

Evaluation races, as on `dev` (DR-132). Two plays of one envelope can thus
order their COMMs differently. Replay does not run the races again. It follows
the decisions that play recorded and checks each of them. The record therefore
holds every decision of the meter: each charge attempt, each operation, the
owner table and the first event that passed a limit.

Each node checks the record of each block, so its size counts. Existing limits
bound the evidence of a run (item 21). A run that crosses one of them is a
recorded `UserFailure`, not a block that the engine retries. The merge adds no
limit.

## Terms

| Term | Meaning |
| --- | --- |
| Recording | The budget recording of one run (`NativeBudgetRecording`): its attempts, retries, owner table and refused event. |
| Journal | The operation journal of one run: one row for each produce and each consume (`NativeOperationRecord`). |
| Attempt | One recorded charge decision: the introduction of a datum or a receive, or a COMM (`NativeBudgetAttempt`). |
| Retry | A later charge of an event that an earlier attempt accepted. It adds no usage ([observed funding outcome](observed-funding-outcome.md)). |
| Occurrence | The session, the causal path and the stage of an attempt. |
| Observation | The measured charge of an attempt (`ByteObservation`): its event id, stage, cost authority and byte counts. A COMM row also has its data-only mask. |
| Restoration | The introduction of a datum that a peek COMM puts back. The COMM pays for it. |
| Evidence | The encoded recording and journal of a run, with its bound source. |
| Evidence limit | One of the existing limits on the evidence of a run, by count or by bytes. |
| Refused event | The first event of a run that did not fit the evidence limits (`RefusedEvent`). |
| Owner table | The owner purses that a run lists, each with its budget and its funded byte. |
| Funded byte | 1 when the purse is a compound whose joint wallet holds REV at the pre-state root. |
| Read log | The owner entries and purses that replay reads, which replay checks after the evaluation. |
| Field | An 8-byte big-endian length, then that many bytes. |

## Symbols

| Symbol | Meaning |
| --- | --- |
| $`e`$ | One recording event: the start of an operation, an attempt, a refused COMM or the source of a COMM. |
| $`U`$ | The evidence that a run holds before the test of an event. It is the fixed header of the recording and the journal with the owner table (`evidence_base`), plus `used`. It has one component for each evidence limit. |
| $`a(e)`$ | The actual size of the event $`e`$, in every component. |
| $`B(e)`$ | The bound on the size of $`e`$, for a COMM source or a refused COMM. |
| $`k`$ | The binds of a journal row: the bind count of a consume, or the largest join of the channel of a produce (N2). |
| $`c(e)`$ | The cost that the test uses: $`B(e)`$ for a COMM source or a refused COMM, and $`a(e)`$ otherwise. |
| $`L`$ | The evidence limits, one component for each limit. |
| $`x \le y`$ | For two evidence values: $`x_{i} \le y_{i}`$ in every component $`i`$. The negation $`x \not\le y`$ means $`x_{i} > y_{i}`$ in some component. |
| $`m`$ | The number of entries of an owner table. |

## Overview

![Class diagram of the record of a block and the evidence of one run. A block record holds one entry for each envelope, the firings of the close and the close order. An entry holds a budget recording of version 5 and an operation journal of version 4. The budget recording holds the attempts, the retries, the owner table and the refused event. A journal row links its introduction and its COMM to attempts.](../diagrams/protocol-6-record-format.svg)

*Figure 1. The record of a block and the evidence of one run. Source:
[`../diagrams/protocol-6-record-format.puml`](../diagrams/protocol-6-record-format.puml).
Render it with `./render.sh protocol-6-record-format.puml` in
`docs/casper/theory/diagrams/`.*

The block record is a protobuf message. The evidence of a run is two fields of
its entry, each in the phlo wire format of
[`wire.rs`](../../../../rholang/src/rust/interpreter/accounting/native_runtime/wire.rs):

| Notation | Encoding |
| --- | --- |
| u8, u64 | A big-endian integer of 1 or 8 bytes. |
| field | A u64 length, then the bytes. |
| field32 | A field of 32 bytes: 40 bytes in all. |
| u256 | A field32 that holds a big-endian 256-bit integer. |
| path delta | The u64 depth of the common prefix with the previous path, the u64 count of new segments, then two u64 for each segment. |
| occurrence | A field32 session, a path delta and a u8 stage: 0 produce introduction, 1 consume introduction, 2 COMM. |

## The block record

`BlockRecordProto` in
[`block_record.rs`](../../../../casper/src/rust/v6/block_record.rs) holds the
record of one block:

| Tag | Field | Content |
| --- | --- | --- |
| 1 | `target` | The hash of the block. |
| 2, 3, 4 | `pre_root`, `mid_root`, `post_root` | The roots before the runs, after the merge and after the close. |
| 5 | `entries` | One `RecordEntryProto` for each envelope, in block order. |
| 6 | `system_deploys` | The system deploys of the close. |
| 11 | `gate` | One gate entry for each envelope. |
| 12 | `settlement` | The settlement of the block. |
| 13 | `void_reason` | 0 for none, 2 for (b), 3 for (c) and 4 for (d). |
| 20 | `close_phlo` | The phlo of the close ([close phlo](protocol-6-close.md#the-close-meter-and-the-close-phlo-item-16)). |
| 22 | `close_firings` | The firings of the close ([step 6](firing-declared-limit.md)). |
| 23 | `close_order` | The close order ([close order](protocol-6-close.md#the-close-order-item-26)). |

`RecordEntryProto` holds the record of one envelope:

| Tag | Field | Content |
| --- | --- | --- |
| 1 | `envelope_id` | The 32-byte `DeployIdV6` of the envelope. |
| 5 | `outcome` | The outcome tag, 0 to 9 without 4. |
| 13 | `user_log` | The events of the run that the user log keeps. |
| 16 | `comm_phlo` | The COMM phlo of the run. |
| 17 | `footprint` | The cells that the run read and wrote, for the merge. |
| 20 | `byte_phlo` | The stored-byte phlo of the run. |
| 21 | `native_recording` | The budget recording, version 5. |
| 22 | `native_operations` | The operation journal, version 4. |
| 23 | `bound_source` | 0 for `SignedLimit`, 1 for `Certificate`. |

Tag 6 of an entry was Greg's compute phlo. Tags 18 and 19 were his surface
cells. The merge meters neither, so these tags stay unused.

The decoder (`BlockRecord::from_proto`) checks these rules:

- A void record has the post root of its pre root and no close phlo.
- A record of (d) carries exactly one failed system deploy, and a record of (b) or (c) carries none.
- A record of (b) or (c) marks every envelope `Voided`, and a record of (d) does not.
- No close firing charges more than its bound, and an exhausted firing charges its bound (`check_close_firings`).
- The close firings are in the order of their encoding, and tag 23 decodes (`CloseTurns::from_entries`).

The digest of a record is the Blake2b256 hash of `RECORD_DIGEST_DOMAIN`
followed by the encoded record (`domain_digest` in
[`record.rs`](../../../../casper/src/rust/v6/record.rs)). BLAKE2b is the hash
of RFC 7693 ([doi:10.17487/RFC7693](https://doi.org/10.17487/RFC7693)).

## The budget recording, version 5 (items 21 and 23)

`encode_native_budget_recording` writes the fields in this order:

| Order | Field | Encoding |
| --- | --- | --- |
| 1 | Domain | The field `f1r3node:native-budget-recording:v5` (`BUDGET_DOMAIN_V5`). |
| 2 | Session | A field32: the identity of the envelope. Each attempt and each row must name it. |
| 3 | Used | A u64: the phlo that the run used against its bound. |
| 4 | Attempts | A u64 count, then each attempt. |
| 5 | Retries | A u64 count, then each retry. |
| 6 | Owner table | A u64 count, then each entry ([the owner table](#the-owner-table-item-25)). |
| 7 | Limit | A u8 0 for none, or a u8 1 and a refused event ([evidence limits](#the-evidence-limits-item-21)). |

The count of attempts plus retries must stay within the attempt limit of the
recording. The decoder refuses the domains of versions 1 to 3, which only
tests keep. A recording of version 4 decodes only with an empty owner table
(`budget_v4_decodes_only_an_empty_owner_table`). A recording of version 5
pairs only with a journal of version 4.

### One attempt

| Order | Field | Encoding |
| --- | --- | --- |
| 1 | Occurrence | Its session, its path delta from the previous occurrence, and its stage. |
| 2 | Observation | The charge that the attempt measured ([the observation](#the-observation-of-an-attempt)). |
| 3 | Decision | A u8: 0 denied by the bound, 1 granted, 2 refused by an owner. |
| 4 | Restorations | A u64 count, then the observation of each restored produce introduction. Only a COMM has them. |
| 5 | Scope flag | A u8 0, or a u8 1 and the u64 index of the COMM attempt that opened the firing scope. |
| 6 | Firing field | Only on a COMM: a u8 0, or a u8 1 and the plan of the firing that it starts. |

The encoder refuses an attempt that is both granted and refused by an owner. The scope
flag and the firing field are the record of a firing (DR-140 item 11). Their
rules are in
[The declared limit of a firing](firing-declared-limit.md#the-record-of-a-firing-item-11).
The decoder bounds the holders of one firing by the field bytes divided by 34
(L2).

### The observation of an attempt

`write_observation` writes the observation of an attempt, a retry or a
restoration:

| Order | Field | Encoding |
| --- | --- | --- |
| 1 | Event id | A field32. |
| 2 | Stage | A u8, as in the occurrence. |
| 3 | Authority | A field: the encoded cost authority of the event. |
| 4 | Measurement | A u8 0, or a u8 1 and three u64: the introduction, transfer and trace bytes. |
| 5 | Legacy amount | A u8 0, or a u8 1 and a u64. |
| 6 | Data-only mask | Only on a COMM row of version 5: a field. Every other row has an empty mask. |

### The data-only mask (item 14)

The data-only mask of a COMM row marks the regions that pay only their cell.
The rule that sets it is in
[The attribution of a COMM row](protocol-6-execution-meter.md#the-attribution-of-a-comm-row-item-14).
Let $`q`$ be the number of regions in the authority of the row. Let $`M_{j}`$
be the bit of the mask for the region at position $`j`$, and let $`|M|`$ be
the length of the mask in bytes.

- $`M_{j}`$ is bit $`j \bmod 8`$ of byte $`\lfloor j / 8 \rfloor`$, counted from the least significant bit.
- The canonical length is 0 or $`\lceil q / 8 \rceil`$ bytes. Each bit at a position of $`q`$ or more is 0.
- A mask that is not empty has a set bit and a clear bit (`canonical_data_only`).
- Only a COMM row has a mask. It is empty when the guard fails or when the data side is empty.

Item 14 extends version 5 in place, with no new domain (`BUDGET_DOMAIN_V5`).
The encoder and the decoder treat the mask as follows:

- `write_observation` writes the mask of a COMM row after the legacy amount, as a field. It writes an empty mask too.
- In every other row it writes no mask, and it refuses a mask there as malformed. It also refuses a mask that is not canonical.
- `read_observation` reads the mask of a COMM row only under the version flag of version 5. It refuses a mask that is not canonical.
- A recording of version 4 decodes with empty masks. The decoder passes the flag to the restorations, the attempts and the retries.
- `observation_bytes` in [`evidence.rs`](../../../../rholang/src/rust/interpreter/accounting/native_runtime/evidence.rs) adds $`8 + |M|`$ for each COMM row of version 5.
- So the evidence limits (item 21) count each recorded byte of the mask.

Replay computes the mask again and compares the observation with the recorded
attempt (`authenticate`). A difference fails the replay with
`NativeBudgetTraceError::Observation`. `region_demands_filtered` refuses a
non-canonical mask, and a mask on a row that is not a COMM
(`NonCanonicalAuthority`). Recordings from before this merge stay unusable.
The merge changes the v6 signatures and deploy ids, and DR-66 item 5 requires
a fresh protocol-6 genesis.

### One retry

A retry has its occurrence and its observation, then two u64. The field
`accepted_attempt` names the attempt that the retry repeats. The field
`fresh_before` counts the fresh attempts before the retry. A retry carries no scope flag and no firing
field.

## The operation journal, version 4 (item 23)

`encode_native_operation_journal` writes the domain
`f1r3node:native-operation-journal:v4` (`JOURNAL_DOMAIN_V4`), a u64 count and
then each row:

| Order | Field | Encoding |
| --- | --- | --- |
| 1 | Session and path | A field32 session and a path delta. |
| 2 | Source | A u8 0 and a produce: channel, hash and persistence byte. Or a u8 1 and a consume: its channels, hash and persistence byte. |
| 3 | Peeks | A u8 0, or a u8 1, a u64 count and one u64 for each peek index. |
| 4 | Footprint | A u64 count, then a field for each channel. |
| 5 | Predecessors | A u64 count, then a u64 index for each row before it. |
| 6 | Introduction | A link: tag 0 an attempt, 1 a retry or 3 a precharged row, each with a u64. Tag 2 means none. |
| 7 | COMM | A u8 0 for none. A u8 1, a COMM source and a link: tag 0 an attempt or tag 1 a retry. A u8 2 and a COMM source alone. |
| 8 | Refusals | A u64 count, then each refused COMM: its COMM source and a u64 position. |
| 9 | Completion | A u8: 0 `Stored`, 1 `Matched`, 2 `Rejected`, 3 `NativeStored`, or 4 `Deferred` with a u64 firing index. |
| 10 | Budget interval | Two u64: the attempt index at the start and at the end of the row. |

A COMM source holds its consume, its produces, its peeks and its repetitions,
each with a count. Version 4 adds three tags to version 3. They are the absent
introduction (tag 2), the COMM source alone (tag 2) and the completion
`NativeStored` (tag 3). Step 6 adds the link to a precharged row and the
completion `Deferred`.

The rules of item 23 for these tags:

- A row lacks its introduction or its COMM only under a recorded limit refusal (F7). Such a row completes `Rejected`.
- Every row keeps its completion.
- A `NativeStored` row has width 0 in the trace binding and logs no user event (F6).
- A `NativeStored` row has COMM tag 0, no refusals and a produce source with no peeks.
- A refused tuple's source counts once (M1). Only a truncated produce carries refusals (M4, L1).
- A substitution is an event with no cost (OQ4).
- A guarded continuation counts as a candidate by its spatial and item match, without an evaluation of its guard (DR-129).
- For a deferral row whose introduction is a retry, the firing index is below the `fresh_before` of the retry.

## The evidence limits (item 21)

![State diagram of the evidence limits of one run. Play tests each recording event before the event changes any state. The first event that does not fit is recorded, and every later event is refused. The run then fails as a user failure and pays its commitment. Replay accepts the record only if the named event occurs and does not fit.](../diagrams/protocol-6-evidence-limit.svg)

*Figure 2. The evidence limits of a run as a recorded outcome. Source:
[`../diagrams/protocol-6-evidence-limit.puml`](../diagrams/protocol-6-evidence-limit.puml).
Render it with `./render.sh protocol-6-evidence-limit.puml` in
`docs/casper/theory/diagrams/`.*

`EvidenceUse` in
[`evidence.rs`](../../../../rholang/src/rust/interpreter/accounting/native_runtime/evidence.rs)
counts the evidence of a run in 16 components. `EvidenceUse::limits` takes
each limit from an existing limit. None of them is a new parameter.

| Components | Limit |
| --- | --- |
| `occurrences`, `restorations` | The attempt limit of the recording. |
| `rows` | The smaller of the attempt limit and the operation limit. |
| `sources`, `footprint_entries`, `predecessor_edges`, `path_segments`, `footprint_bytes` | The wire limits of the journal. |
| `recording_bytes`, `operation_bytes` | The field bytes of the phlo wire, at most its total bytes. |
| `log_events`, `log_bytes` | The limits of the user log. |
| `regions`, `authority_bytes` | The measured region limits: 4,096 regions and 262,144 authority bytes. |
| `purse_bindings`, `purse_bytes` | The measured purse limits: 4,096 bindings and 131,072 binding bytes. |

The region and purse limits are cumulative over a run. So `client_usage` and
`lane_overrun` cannot return an error. The total evidence bytes, 4,194,304,
bound the prefix of the user log. The 8-byte firing index of a
deferral and the 8-byte row index of a precharged link count too.

### The admission of one event

Play admits a recording event $`e`$ only if

```math
U + c(e) \;\le\; L .
```

It decides before the event changes any state, with the function that replay
uses (`EvidenceUse::admits` in `admit_evidence`). An admitted event adds its actual size, so $`U`$
becomes $`U + a(e)`$. The cost $`c(e)`$ is the actual size, except for a COMM
source and a refused COMM. The cost of a COMM source is a bound, because play
decides before it picks the candidate of the COMM. The cost of a refused COMM
is the bound of its position, 8 bytes, which equals its actual size.

```text
⟨Admit one recording event⟩ ≡
function ADMIT(e)
    if limit ≠ ⊥: refuse e and publish its ticket     ▹ the refusal is sticky
    if e cannot be prepared: limit ← e; refuse e and publish its ticket   ▹ F5
    if U + c(e) ≤ L in every component
        record e; U ← U + a(e)
    else
        limit ← e; refuse e                             ▹ RecordingLimitExceeded
```

Play tests the COMM source of a row with $`k`$ binds at `comm_source_bound`.
The binds of a row bound every COMM source of the row (N2). So each count of
channels, produces, peeks and repetitions of the source is at most $`k`$:

```math
B(e)_{\mathit{sources}} = 4k + 1, \qquad B(e)_{\mathit{operation\_bytes}} = 73 + 218\,k .
```

Every other component of the bound is 0. Here 73 bytes are the fixed part of a
COMM source (`COMM_SOURCE_FIXED_BYTES`).
Each bind adds a channel field of 40 bytes, a produce of 81 bytes, a peek of
8 bytes and a repetition of 89 bytes. A refused COMM adds its 8-byte position
(`REFUSAL_OVERHEAD_BOUND`).

The refusal is `RecordingLimitExceeded`, of class User. The run is a
`UserFailure` and pays its commitment. Play takes the native ticket of an
event before the first step that can fail. So a refused event leaves a valid
recording (F5). A COMM whose construction fails after the capture of its
source cannot be prepared. Play names it as the attempt of its row at the COMM
stage, and the row keeps its source as a COMM source alone
(`refuse_unpreparable_comm`).

The tests
`authority_bytes_crossing_the_measured_limit_are_refused_at_the_comm` and
`regions_crossing_the_measured_limit_are_refused_at_the_comm` check the
measured limits.

### The refused event

`NativeBudgetRecording.limit` names the first event that did not fit:

| Tag | Variant | Payload |
| --- | --- | --- |
| 0 | `Start` | The 32-byte source digest of the operation that did not start. |
| 1 | `Attempt` | The u64 row and the u8 stage of the attempt. |
| 2 | `Refusal` | The u64 row of the refused COMM. |
| 3 | `CommSource` | The u64 row of the COMM source. |

The owner table always fits its field, so tag 4 for the owner table is
withdrawn. Tag 5 for a firing is withdrawn too. Replay checks that the named
event occurs and does not fit. Otherwise the record differs.

### The margin rule

The test at the bound changes a run only at the margin (M5). Lemma 1 states
the rule, and the Rocq result `margin_only_difference` proves it.

**Lemma 1 (the margin rule).** Fix the schedule of a run, so that the next
event depends only on the earlier events and decisions. Rule B tests each COMM
source and each refused COMM at its bound, as the code does. Rule A tests them
at their actual sizes. Both rules test every other event at its actual size,
and both add actual sizes to $`U`$. Then the two rules make the same decision
at every event, or they first differ at a COMM source or a refused COMM
$`e`$ where

```math
U + a(e) \le L \quad\text{and}\quad U + B(e) \not\le L .
```

*Proof.*

1. Let $`e`$ be a COMM source or a refused COMM. Then $`a(e) \le B(e)`$. For a COMM source, the binds of its row bound each count (N2). `comm_source_bound` gives the size at those counts. For a refused COMM, both sizes are the 8 bytes of its position.
2. Assume that the rules differ somewhere, and let $`e`$ be the first event where they differ. Before $`e`$, they made the same decisions. So both rules offer the same $`e`$. Both added the same actual sizes, so both hold the same $`U`$.
3. If $`e`$ is not a COMM source or a refused COMM, both rules test $`U + a(e) \le L`$, and they agree. That contradicts the choice of $`e`$. So $`e`$ is a COMM source or a refused COMM.
4. At $`e`$, rule B tests $`U + B(e) \le L`$, and rule A tests $`U + a(e) \le L`$. By step 1, a pass of rule B implies a pass of rule A. So the rules differ exactly when rule A admits and rule B refuses, which is the condition of the lemma.
5. If the rules differ nowhere, they make the same decision at every event.

$`\blacksquare`$

For a refused COMM, $`a(e) = B(e)`$, so the first difference is always at a
COMM source.

So the count `used` holds the actual bytes, and the bound applies only at
admission. The tests `bound_refuses_only_at_the_margin` and
`used_counts_actual_source_bytes` check the rule.

## The owner table (item 25)

The owner table records the custody, the budget and the funded byte of each
entry, and no signature (option G). `write_owner_table` writes a u64 count and
then each entry:

| Order | Field | Encoding | Bytes |
| --- | --- | --- | --- |
| 1 | Custody | A field32: the custody key of the purse. | 40 |
| 2 | Budget | A u256: the budget of the purse in the run. | 40 |
| 3 | Funded | A u8: 0 or 1. | 1 |

The custody keys are strictly ascending, and the funded byte is 0 or 1. The
decoder refuses any other table. A table of $`m`$ entries has

```math
8 + 81\,m \ \text{bytes}, \qquad\text{so a table of room 64 has } 8 + 81 \cdot 64 = 5192 \ \text{bytes.}
```

The test `owner_table_without_signatures_fits_at_room_64` checks this size.

### The funded bit

The funded bit of an unlisted compound vault is a function of the pre-state
root alone. The binding reads it lazily through a read-only source
(`PreStateFunding::joint_wallet_funded`). Play writes the funded byte from its
one read, and replay compares it. A read error is a fault of this node only:
an error in play and a `Fault` in replay.

The binding constructor `with_pre_state_funding` requires the source (U3).
After a read error, `vault_funded` keeps the first error and reads nothing
more, and the run is void. Owner shares and hold shares use one function. The
transferee test A5 passes a funded joint transferee only with a positive
vault. A funded bit is 1 exactly when the joint wallet of the compound has a
positive balance at the pre-state (`joint_wallet_funded` in
[`meter.rs`](../../../../casper/src/rust/v6/meter.rs)).

### Replay of the table

Replay builds the owner table from the record, with no store read
(`v6_recorded_owner_table`). The funded reads of unlisted compound vaults at
the pre-state root stay in both roles. So the replay binding also keeps the
pre-state source (R3-2).

Replay reaches the table only through accessors that log their reads. So the
read log is complete by construction. It covers the table of the binding and
the `OwnerReservation` of the fold (R3-3). Each accessor takes the
`OwnerPurse` and logs it. `OwnerTable::is_funded` is the only point that logs
a funded read (R3-6). The transferee test of a matched row
(`check_transferee`) only logs its reads and adds no consulted purse.

After the drain, `verify_reads` checks each entry that replay read. The
signature of the read must name the wallet of the custody. The budget and the
funded byte of the entry must equal their values at the pre-state.
`owner_end_check` rejects a replay that consulted an unlisted purse while the
table had room. `OwnerTotals.signatures` keeps the smallest signature of each
custody, as the check after the drain does. Settlement takes the owner of a
drawn purse from it.

### Rule RC

Option G alone failed its model (model 6.2). A join that named one channel
twice let a recorded pass omit a consulted purse and still pass the check of
replay. Rule RC repairs it. The owner checks of replay buffer the
consultations of each channel of a match. At the end of the channel,
`settle_channel` commits them or drops them:

- On a channel that the join names once, the checks commit the consultations when no datum of the channel passes. They drop them when a datum passes.
- On a channel that the join names more than once, each pattern commits its consultations up to and including its pick.

Play sorts the data of a channel that a join names more than once by source
hash, the incoming datum first (DR-129, `order_repeated_channels`). Replay
walks such a channel in the same order, and rule RC rests on this order
(R3-5). So the consulted set of such a channel needs no assumption that the
patterns are independent. The checks of the named event of a limit refusal
consult nothing.

## Differences from Greg's code

- Greg's entry tags 6, 18 and 19 stay unused. The merge meters neither his compute phlo nor his surface cells.
- The record carries the evidence of the branch's meter, tags 21 to 23 of an entry. Greg's record has no such fields.
- The owner table of the branch, with its funded byte, has no counterpart in Greg's record.

## Verification

The [Verification section of DR-139](../cost-accounting-decision-records.md#dr-139--the-ca-canary-merge-of-2026-11-25-runs-gregs-protocol-6-pipeline-with-the-branchs-cost-accounting)
lists every model, proof and test with its result. In short:

| Part | Model or proof | Tests |
| --- | --- | --- |
| Evidence limits (item 21) | [`NativeAttemptReplay.tla`](../../../../formal/tlaplus/cost_accounted_rho/NativeAttemptReplay.tla) | `authority_bytes_crossing_the_measured_limit_are_refused_at_the_comm`, `purse_bindings_and_binding_bytes_crossing_their_limits_are_refused` |
| Journal V4 and the margin rule (item 23) | `NativeAttemptReplay` for journal V4 and [`NativeAttemptReplay.v`](../../../../formal/rocq/cost_accounted_rho/theories/NativeAttemptReplay.v) | `bound_refuses_only_at_the_margin`, `used_counts_actual_source_bytes` |
| Funded bit (item 25) | [`CompoundOwnerAllocation.tla`](../../../../formal/tlaplus/cost_accounted_rho/CompoundOwnerAllocation.tla) and section 8 of [`TokenConservation.v`](../../../../formal/rocq/cost_accounted_rho/theories/TokenConservation.v) | `the_record_carries_the_funded_bytes_of_the_binding` |
| Owner table and rule RC (item 25) | [`NativeOwnerRefusal.tla`](../../../../formal/tlaplus/cost_accounted_rho/NativeOwnerRefusal.tla) and [`NativeOwnerRefusal.v`](../../../../formal/rocq/cost_accounted_rho/theories/NativeOwnerRefusal.v) | `owner_table_decoder_rejects_unsorted_custody`, `read_log_keeps_the_smallest_signature_of_each_custody` |
| Versions (item 25) | none | `budget_v4_decodes_only_an_empty_owner_table` |
| Data-only mask (item 14) | none: the tests bind the wire | `the_data_only_mask_is_canonical_and_least_significant_bit_first`, `a_masked_comm_row_round_trips_and_version_4_decodes_an_empty_mask`, `a_non_canonical_mask_is_malformed`, `observation_bytes_equals_the_encoded_length_with_a_mask`, `a_flipped_mask_bit_fails_replay_with_observation` |

The TLA+ models rest on the temporal logic of actions
([doi:10.1145/177492.177726](https://doi.org/10.1145/177492.177726)). TLC
checks each model with a failing configuration for each safety property. The
Rocq proofs are closed under the global context.

## Code map

| Part | File | Main functions |
| --- | --- | --- |
| Block record | [`block_record.rs`](../../../../casper/src/rust/v6/block_record.rs) | `BlockRecordProto`, `RecordEntryProto`, `check_close_firings` |
| Wire format | [`wire.rs`](../../../../rholang/src/rust/interpreter/accounting/native_runtime/wire.rs) | `encode_native_budget_recording`, `encode_native_operation_journal`, `write_observation`, `read_observation`, `write_owner_table`, `write_limit` |
| Evidence limits | [`evidence.rs`](../../../../rholang/src/rust/interpreter/accounting/native_runtime/evidence.rs) | `EvidenceUse`, `comm_source_bound`, `REFUSAL_OVERHEAD_BOUND`, `observation_bytes` |
| Data-only mask | [`byte_receipts.rs`](../../../../rholang/src/rust/interpreter/accounting/byte_receipts.rs) | `ByteObservation`, `data_only_mask`, `data_only_bit`, `canonical_data_only` |
| Admission | [`recording.rs`](../../../../rholang/src/rust/interpreter/accounting/native_runtime/recording.rs) | `admit_evidence`, `add_evidence` |
| Owner table | [`owner_funding.rs`](../../../../rholang/src/rust/interpreter/accounting/owner_funding.rs) | `OwnerTable`, `OwnerTableEntry`, `take_notes` |
| Recorded table and read checks | [`meter.rs`](../../../../casper/src/rust/v6/meter.rs) | `v6_recorded_owner_table`, `verify_reads`, `owner_end_check` |

## References

1. Lamport L. The temporal logic of actions. *ACM Transactions on
   Programming Languages and Systems* 16(3):872-923, 1994.
   [doi:10.1145/177492.177726](https://doi.org/10.1145/177492.177726).
2. Saarinen M-J (editor), Aumasson J-P. The BLAKE2 cryptographic hash
   and message authentication code (MAC). RFC 7693, 2015.
   [doi:10.17487/RFC7693](https://doi.org/10.17487/RFC7693).
