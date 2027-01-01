# f1r3node-rust open-issue HAZOP, root-cause analysis and rholo comparison — 2026-12-31 audit

This directory records an independent, read-only review of the
`F1R3FLY-io/f1r3node-rust` open backlog and code, with a HAZOP and
root-cause analysis of the open issues and of the f1r3fly code and semantics
compared with rholo.

- **Date of snapshot:** 2026-12-31
- **Open issues reviewed:** 93 (all open issues in the repository at that time,
  including all bodies and comments)
- **New findings filed in this repository:** 15 P0/P1 issues (#1561–#1575)
- **Root-cause analysis filed:** issue #1577
- **Code changes:** none; this pull request adds the audit documents only

Issue numbers written as `#NNNN` in these documents refer to
`F1R3FLY-io/f1r3node-rust` issues unless stated otherwise. Terminology follows
[the glossary](../../Glossary.md), including
[execution attempt](../../Glossary.md#execution-attempt),
[cost accounting](../../Glossary.md#cost-accounting),
[receipt](../../Glossary.md#receipt), [claim](../../Glossary.md#claim),
[discharge](../../Glossary.md#discharge),
[negative control](../../Glossary.md#negative-control),
[evidence package](../../Glossary.md#evidence-package) and
[committed outcome](../../Glossary.md#committed-outcome).

## Pinned references

| Repository | Ref | Commit |
|---|---|---|
| `F1R3FLY-io/f1r3node-rust` | `master` (default; tree identical to `dev` `efe7471913`) | `3fe59ddf467b4fa86dd6f85878032674d0bc3a18` |
| `F1R3FLY-io/f1r3node-rust` | `ca-release` | `f8553bcb8c646b8f2541386146e87b6d18dce375` |
| `F1R3FLY-io/f1r3node-rust` | `ca-canary` | `b7294a208bdeef786ddf216c4f9dc4ebb0a4d5d5` |
| `rhovision-org/rholo` (comparison reference) | `origin/dev` | `54bcb4c041f63dd7fbd5042de56acbf610bf3f8d` |

All code citations in these documents use the form `path:line @ ref (short SHA)`
and were checked against the pinned commits. `master` at the pinned commit has
the same tree as `dev` `efe7471913`, so citations apply to both.

## Method and limits

1. Every open issue was read with its comments and triaged by component, type,
   current state, claimed root cause, proposed priority and overlap with other
   issues (`triage.md`).
2. Eight subsystem reviews applied HAZOP guide words — No/Not, More, Less, As
   well as, Part of, Reverse, Other than, Early, Late, Before, After,
   Simultaneous — to the code and recorded cause, consequence, existing
   safeguard, finding, evidence and rholo counterpart (`hazop.md` and
   `findings/`).
3. f1r3fly code and semantics were compared with rholo's law register
   (`spec/laws.tsv`, `spec/LAWS.md`), typed kernel (`spec/Rchain/Typed/`,
   `shared/src/typed/`) and Rust witnesses (`rholo-comparison.md`).
4. Every P0/P1 candidate was re-read in the cited source before filing and
   de-duplicated against open and closed issues and PRs. Hypotheses and P2/P3
   candidates stay in the per-cluster reports and are not filed as P0/P1
   issues.

**Limits.** This is static code review at the three pinned SHAs. No f1r3fly
build, node, test, soak or traffic was run. Measurements quoted in the documents
are from issue comments, not re-run here. Priorities are audit proposals, not
maintainer decisions. Issues #1388 and #1392 have reproduction logs withheld by
maintainers, so their root cause is not established here. Issues #1480, #1481
and #1471 concern code that exists only on the open PR #1307 branch, not on the
pinned refs.

## Documents in this directory

| Document | Contents |
|---|---|
| [`rca-open-issues.md`](./rca-open-issues.md) | Root-cause analysis of the 93 open issues (filed as issue #1577): backlog shape, six systemic causes, stale-fixed issues, recommendations |
| [`new-findings.md`](./new-findings.md) | The 15 new P0/P1 findings filed as issues #1561–#1575, with evidence, impact and suggested direction |
| [`p2-p3-register.md`](./p2-p3-register.md) | Every new P2/P3 candidate (confirmed and hypothetical/latent) with evidence, disposition and overlap; the 17 confirmed findings are filed together as issue #1579 |
| [`triage.md`](./triage.md) | Full 93-row triage: component, type, state, claimed root cause, proposed priority, overlap |
| [`hazop.md`](./hazop.md) | Combined HAZOP worksheets across all eight clusters |
| [`rholo-comparison.md`](./rholo-comparison.md) | f1r3fly ↔ rholo code and semantics comparison by cluster |
| [`findings/A-language-guards.md`](./findings/A-language-guards.md) | Protocol selection, guard semantics, interpreter/reducer, cost accounting (13 issues) |
| [`findings/B-rspace-state.md`](./findings/B-rspace-state.md) | RSpace and state: cold store, export/import, partial local state (3 issues) |
| [`findings/C1-casper-merge-finality.md`](./findings/C1-casper-merge-finality.md) | Casper DAG, merge, finality, settlement, equivocation (22 issues) |
| [`findings/C2-casper-protocol7-perf.md`](./findings/C2-casper-protocol7-perf.md) | Protocol 7 performance, liveness, soak evidence, architecture (7 issues) |
| [`findings/D-sync-checkpoint-join.md`](./findings/D-sync-checkpoint-join.md) | Sync, checkpoint import, catch-up, join (5 issues) |
| [`findings/E-comm-streams-network.md`](./findings/E-comm-streams-network.md) | Comm, inbound streams, peer discovery and reconnect (4 issues) |
| [`findings/F-node-deploy-api.md`](./findings/F-node-deploy-api.md) | Node lifecycle, deploy pool/queue and HTTP/gRPC API (10 issues) |
| [`findings/G-cross-cutting-ci-formal.md`](./findings/G-cross-cutting-ci-formal.md) | Cross-cutting error handling, protocol gating, formal claims, CI/process (29 issues) |

The "draft-ready" sections in the per-cluster reports correspond to the issue
bodies consolidated in [`new-findings.md`](./new-findings.md); dedupe queries
and open questions remain in the per-cluster reports.

## Results at a glance

Triage proposed **2 P0, 27 P1, 39 P2 and 25 P3** among the 93 open issues.
Two new P0 and 13 new P1 findings were filed from this audit:

| Issue | Priority | Finding | Suggested direction |
|---|---|---|---|
| [#1561](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1561) | **P0** | Inbound compressed stream restores to an uncapped header-declared length (up to ~2 GiB from a tiny payload) | Reject non-positive and over-cap `content_length` before calling the decompressor; pass a decompressed-size cap into `restore`; test a small compressed payload with an oversized declared length |
| [#1570](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1570) | **P0** | Both gRPC servers bind `0.0.0.0` ignoring `api-server.host`; internal gRPC exposes REPL (`Cost::unsafe_max`), Propose, LSP without auth; admin router wildcard CORS | Bind both gRPC servers to the configured host; default internal gRPC/REPL to loopback or add auth; add Origin guard; stop publishing 40402/40405 in default manifests |
| [#1562](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1562) | P1 | Inbound stream intake has no aggregate byte, concurrency or chunk budget | Add in-flight byte budget (headers included), bounded concurrent streams, blob slots and chunk cap; refuse overrun at the chunk |
| [#1563](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1563) | P1 | Kademlia RPC is plaintext and unauthenticated and trusts the `sender` field | Mutual TLS with certificate-to-sender binding, per-identity rate limit, resolved private/local address guard, decode cap, connect-round budget |
| [#1564](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1564) | P1 | Connections table is unbounded and handshake response registers unvalidated endpoints | Cap the table with eviction; require handshake state; validate endpoint network class and private/local ranges; rate-limit handshakes |
| [#1565](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1565) | P1 | Protocol 7 v6 validation updates the attestation tally before later checks can reject the block | Move `observe_block` to the valid-block admission path or roll back on refusal; derive the state-floor quorum from DAG content |
| [#1566](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1566) | P1 | Protocol 7 process-global `UNRUN` map grows without bound and makes block facts restart-dependent | Bound/prune it with the retained window or persist/recompute unrun sets with the record |
| [#1567](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1567) | P1 | ca-release/ca-canary lack the signing-record own-sequence guard from #1372 | Port `SigningRecord` hold/record to both ca branches for both proposer paths; add restore regression tests |
| [#1568](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1568) | P1 | LFS block-request leg has no overall/no-progress deadline | Add a bounded deadline and typed error so `retry_restore` runs; treat non-skippable pruned replies as errors |
| [#1569](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1569) | P1 | Floor containment and settled-rejection guard ignore persisted failed-precharge effects | Include failed-deploy effects in state facts or stop persisting precharge state on failure; add a containment regression |
| [#1571](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1571) | P1 | Protocol 7 `exploratoryDeploy` and other non-v6 runtimes run with `seal_records` off | Make seal-record semantics a function of the active protocol at runtime construction; keep exploratory and block runtimes on the same witness |
| [#1572](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1572) | P1 | Match-case guard evaluation is uncharged and clones bound values per reference | Charge guard evaluation through the reducer cost schedule/meter; or meter and bound `rho_pure_eval` per call; test guard work charges |
| [#1573](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1573) | P1 | ca-release/ca-canary lack the deferred-value state-export fix (#1506) | Backport #1506 with wire fallback and tests; coordinate with #1474 and the CA soak gate |
| [#1574](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1574) | P1 | `max-number-of-parents` is node-local config used in `InvalidParents` validity | Source it from chain state or hard-fail on mismatch; same for `shard-name`; restrict `disable_validator_progress_check` |
| [#1575](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1575) | P1 | Deploy ingress has no default concurrency/rate/term-byte bound and parses before pool limits | Set a safe default in-flight limit, add per-deployer/peer rate and term-byte limits, guard before signature/parse |

New P2/P3 candidates found by the audit — 17 confirmed code-level findings and
10 hypotheses/latent items — are recorded in
[`p2-p3-register.md`](./p2-p3-register.md) with their disposition. The 17
confirmed findings were filed together as single tracking issue **#1579**; the
hypotheses/latent items were not filed. The 64 open issues already in the
tracker that the triage rated P2/P3 remain in [`triage.md`](./triage.md).

## Systemic root causes

The full analysis is in [`rca-open-issues.md`](./rca-open-issues.md); in short:

1. **Branch divergence.** Fixes merged on `master`/`dev` are missing from
   `ca-release`/`ca-canary` (and some ca fixes are missing from `ca-release`),
   while Protocol 7 fixes sit in unmerged PRs or branches. This leaves
   #1275, #1276, #1462, #1513, #1419, #1471, #1335 and #840 fixed or partly
   fixed on some refs but still open; it also causes #1567 and #1573.
2. **Node-local flags/configuration as consensus semantics.** `seal_records`,
   guard evaluators, `max-number-of-parents` and pre-validation tally updates
   select consensus-visible behaviour instead of a typed protocol witness
   (#1540, #1451, #1452, #1565, #1571, #1574).
3. **Non-total state accounting and settlement.** Failed-precharge effects are
   dropped by merge and invisible to containment (#1427, #1569); Protocol 7
   conflicts lack a reason-carrying rejection ledger (#1417); receipts and
   `Pending` status are wrong on normal operations (#1548, #424, #1497).
4. **Shared boundaries without aggregate bounds or authentication.** Streams,
   Kademlia, connection table, gRPC listeners, deploy ingress, match guards and
   DAG locks (#1561–#1564, #1566, #1568, #1570, #1572, #1575, #1508, #1544,
   #1378, #1536, #1151, #1448, #1541).
5. **Restore/sync trust and liveness.** Bootstrap-only routing and trust,
   120-second state-root waits, unmerged checkpoint import defects (#1480,
   #1481) and a replay path that is not protocol-typed (#1410, #1539, #1471,
   #1568, #925).
6. **Evidence, claims and CI drift.** CbC claim hashes drifted or claims stayed
   pending (#777, #1188, #1230), soak baselines mixed protocol versions before
   #1545, and test/CI items remain (#814, #833, #840, #1014, #1454–#1457,
   #1374).

## Suggested remediation order

1. **Fix the two P0 findings first:** #1561 (decompressed-length cap before
   allocation) and #1570 (bind gRPC to `api-server.host`, protect/loopback the
   internal REPL/Propose surface, admin Origin guard, manifests).
2. **Align the release branches before the next Protocol 7 release.** Forward
   port the master safety/recovery fixes to `ca-release` and `ca-canary`:
   #1372 signing record/validator recovery (#1567), #1463 (#1462), #1515
   (#1513), #1506/#1503 (#1573) and the anchor-proof hardening (#1079).
   Separately promote to `ca-release` the fixes already on `ca-canary`: #1501
   (#1275/#1276) and #1487 (#1419) (both merged on `ca-canary`; absent from
   `master`). Both CA pins also enforce `READY_AGE_LIMIT_DISPATCHES = 32`
   (`casper/src/rust/blocks/ingest/dependency_tracker.rs:15,299`). Add a
   branch-fix matrix to issue triage.
3. **Do not merge PR #1307 until #1480 and #1481 are fixed** with negative
   controls; close #1471 only when that fix is merged.
4. **Make protocol semantics typed.** Derive seal/guard semantics from the
   active protocol at runtime construction (#1540, #1452, #1571); move
   `observe_block` after all validation checks (#1565); source
   `max-number-of-parents` from chain state or hard-fail on mismatch (#1574);
   use one total, metered guard decision covering receive and match (#1572,
   #1450, #1451).
5. **Bound and authenticate shared boundaries.** Decompressed-length cap
   (#1561), aggregate stream budget (#1562), mutual-TLS Kademlia (#1563),
   connection cap/endpoint validation (#1564), gRPC bind/auth (#1570), default
   deploy-ingress limit (#1575), LFS block deadline (#1568), `UNRUN` bound
   (#1566), plus the existing #1508, #1544, #1378, #1536, #1151 and #1448.
6. **Make state accounting total.** Include or revert failed-precharge effects
   (#1569, #1427), add a reason-carrying rejection ledger, and make
   settlement/receipt status total (#1417, #1548, #424, #1497).
7. **Restore/sync.** Handle pruned state-root replies and fan out root requests
   beyond the bootstrap (#1410, #1539), add the block-leg deadline (#1568),
   finish the #1335 traversal fix (PR #1474), and add negative controls for
   #1480/#1481 before #1307 lands.
8. **Evidence hygiene.** Recomputing CbC digests detects drift; under the
   binding acceptance rule (`docs/Glossary.md#binding-acceptance`) a changed
   accepted artifact returns the claim to pending, so preserve the historical
   record, rerun the affected checks and obtain fresh acceptance where
   required (#777, #1230, #1188). On the release pin
   `CLAIM-PROTOCOL-7-VERDICT-001` records `c8e3ea…` for `finalization_runner.rs`
   while the file hashes to `6a5ee6…`; the buffer claim also needs a decision
   on C7 (#1188, #1230). Run the ignored FileIO replay tests and fix the P2/P3
   candidates recorded in the per-cluster reports, keep soak baselines
   protocol-aware (#1187, #1545), and close the stale-fixed issues listed
   above.

## Existing open issues rated P0/P1 (already tracked; not re-filed)

P0: #948 (persistent send to a non-deterministic service cannot be replayed;
PR #1017 unmerged) and #1151 (DAG insert lock hold; declared P0 in its comment,
P1 by the rubric).

P1: #424, #925, #1127, #1335, #1373, #1388, #1392, #1410, #1417, #1419,
#1427, #1428, #1448, #1451, #1452, #1453, #1471, #1480, #1481, #1508, #1518,
#1536, #1539, #1540, #1544, #1548, #1554. Per-issue rationale is in
[`triage.md`](./triage.md).

## Reproduce or extend the review

The working set for re-checking a citation is: check out the pinned commit, open
the cited file at the cited line, and run the same `grep`/`sed` check used in the
per-cluster report. The open-issue snapshot was 93 open issues on 2026-12-31;
GitHub issue state has since moved as the 15 new findings, #1577 and #1579 were filed.
No generated data, secrets or credentials are included in this directory.
