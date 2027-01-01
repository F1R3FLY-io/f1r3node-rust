**Priority:** Analysis / process (not a defect finding)
**Category:** root-cause analysis of the open backlog; suggested labels: `bug`, `cost-accounting`, `testnet-path`

**Refs analysed:** `master` `3fe59ddf467b4fa86dd6f85878032674d0bc3a18`;
`ca-release` `f8553bcb8c646b8f2541386146e87b6d18dce375`; `ca-canary`
`b7294a208bdeef786ddf216c4f9dc4ebb0a4d5d5`. rholo reference: `origin/dev`
`54bcb4c041f63dd7fbd5042de56acbf610bf3f8d` (law register, typed kernel and Rust
witnesses). Open-issue snapshot: 93 open issues on 2026-12-31, including all
bodies and comments.

## Method

Every open issue was read and triaged, then eight subsystem reviews ran a
HAZOP (guide words No/Not, More, Less, As well as, Part of, Reverse, Other than,
Early, Late, Before, After, Simultaneous) over the code at the three pinned refs
and compared f1r3fly semantics with rholo's laws and typed state kernel.
Every P0/P1 candidate was re-read in the cited source before filing; hypotheses
remain open questions. This was a static review: no f1r3fly build, node or
traffic was run, and the measurements quoted below are from issue comments, not
re-run here.

## 1. Backlog shape

Proposed priorities (full table in `triage.md`): **2 P0,
27 P1, 39 P2, 25 P3**. By area: Casper/DAG/merge/finality 22 issues; language,
guards and cost accounting 13; sync/checkpoint/join 5; RSpace/state 3; comm and
streams 4; node/deploy/API 10; Protocol 7 performance/liveness/soak 7;
cross-cutting CI/formal/process 29.

Roughly a quarter of the backlog is Protocol 7-specific, and most of those
issues are observed on `ca-canary`/`ca-release`, not on `master`. Labels: 27
`bug`, 23 `enhancement`, 22 `cost-accounting`, 9 `ci`; 34 issues have no label.
39 issues carry comments (117 comments), several with detailed measurements.

## 2. Systemic root causes

### R1 — The master/dev line and the ca release-train line have diverged; fixes are not forward-ported

The single largest cause of open and stale issues. Fixes merged to `dev`/
`master` are missing from `ca-release`/`ca-canary`, and fixes merged to
`ca-canary` are missing from `ca-release`:

| Fix | Present on | Missing from | Consequence |
|---|---|---|---|
| #1372 validator recovery / durable signing record (`f9068320d`) | master | ca-release, ca-canary | New issue #1567: restored validator can re-sign a sequence and be slashed; closed #1062 still reproduces on ca |
| #1463 fork-choice main-chain selection | master | ca-release, ca-canary | #1462 still open and live on ca (`snapshot.rs:893-895`) |
| #1501 (Fixes #1275, #1276) | ca-canary | ca-release | #1275/#1276 still open; ca-release walks ancestry twice and reports `StateChanged` |
| #1515, #1493, #1479 retry/ancestry walk reductions | master | ca-release, ca-canary | #1513, #1552 still open on ca |
| #1503/#1506 deferred-value state export | master | ca-release, ca-canary | New issue #1573: oversized value makes LFS/horizon sync unfinishable on ca |
| #1487 cold-store cell fix | ca-canary | ca-release | #1419 passes on ca-canary (retested 2026-12-29) but ca-release still grows ~458 KiB/deploy |
| #1152/#1210 DAG insert batching | master (and ca?) | pending soak proof | #1151 open, lock hold still blocks tip reads |

Protocol 7 work also sits on unmerged branches: the checkpoint import of #1307
(open PR on `ca/fix-execution-api-and-restore`) has known unfixed defects
#1480/#1481; #1471's cause exists only on #1307's intermediate commits and is
fixed at the unmerged PR head `7f0df98a3`; #1335's remaining step is in draft PR
#1474; #1410/#1539's requester-side fix is on unmerged branch `9bfca7831`.
Issue state does not reflect which branch or PR carries the fix.

### R2 — Node-local flags and configuration select consensus-visible semantics

Several issues share one cause: a runtime flag, local config or side map selects
behaviour that consensus depends on, instead of a typed protocol/phase value or
validated chain state.

- #1540, #1452, #1451, #1450: guard semantics and `seals_recorded` selection;
  two evaluators (`rho_pure_eval` vs reducer `eval_expr`) drift and every
  error collapses to `Err(_) => false` (silent never-fire case / never-match).
- #1571 (new): Protocol 7 `exploratoryDeploy` and other non-v6 runtimes run
  with `seal_records = false` while v6 play/replay/close set true; APIs preview
  under legacy wallet/seal rules.
- #1574 (new): `max-number-of-parents` is local config used in
  `InvalidParents` validity, while the repo's own doctrine hard-fails local
  fallback for other consensus parameters.
- #1565 (new): v6 `observe_block` updates the node-local attestation tally
  before later validation checks can reject the block; `state_floor` derives
  from that tally.
- #1518: independent execution of one deploy charges different search phlo on
  the legacy protocol (Protocol 7 suppresses via free searches, a recorded
  interim decision).
- #1529: CbC claim wording ("cannot read stops startup") differs from code
  falling back to defaults for absent policy.
- #1572 (new): match-case guard evaluation is uncharged and clones bound values
  per reference (O(references × value size) work for linear parsing phlo).

The rholo counterpart is Law 51 (`Split`/`Historic`), Law 132a/b/c (typed
phase state, validated boundary, named non-advancing reason) and the typed
kernel in `spec/Rchain/Typed/State.lean` / `shared/src/typed/`.

### R3 — State-effect accounting and settlement are not total

- #1427: a deploy that fails precharge keeps its persisted state effects but
  `BlockIndex` skips failed deploys; a DAG merge drops a vault handler and
  records nothing in `rejectedDeploys`.
- #1569 (new): `state_contains`, `effect_in_state_of` and
  `assert_no_settled_rejection` use the same "non-failed deploys +
  applied_from_scope" fact set and are blind to persisted failed-precharge
  effects, so a floor candidate or merge missing a finalized effect is not
  refused.
- #1417 (Protocol 7): parallel envelope execution from one pre-state marks
  conflicting same-wallet/channel envelopes `Conflicted`; a later re-inclusion
  of the sig is refused as `AlreadyIncluded`; the 2026-12-29 retest on
  ca-canary `b7294a208` still reports 72/597 (12.1%) first-phase deploys
  finalized per cell vs 597/597 on dev. Conflicted envelopes are not recorded
  in `rejected_deploys` and carry no reason.
- #1548: retry through another validator leaves the canonical receipt as the
  `NotRun` retry envelope while the transfer settled from the earlier
  `Completed` inclusion.
- #424: deploys beyond an LFS node's history report `Pending` forever instead
  of an "outside history" answer.
- #1497: `faultTolerance` in the API differs per node for the same finalized
  block (stored live-oracle value vs node-local normalization).
- #1127: a transient `IncompatibleFinalizedFork` becomes `BugError` and fails a
  propose; `hold_for` only holds when `ftt <= 0`.

The rholo counterparts are Law 126 (seven-stage total settlement, only
finalized success confirms) and Law 133a/b (deterministic conflict resolution
in the finalizing layer, every rejected chain recorded with a non-empty reason,
only local faults fail a merge); typed forms in
`shared/src/typed/{merge.rs,settlement.rs}`.

### R4 — Shared boundaries lack aggregate bounds, authentication or ownership

- #1561 (new, P0): `StreamHandler` decompresses a compressed inbound stream to
  the header's `content_length` (i32, up to ~2 GiB) with no cap; `lz4_flex`
  allocates that length before decompressing; tiny payload, remote OOM.
- #1570 (new, P0): both gRPC servers bind `0.0.0.0` ignoring `api-server.host`;
  internal gRPC exposes REPL (`Cost::unsafe_max()`, no rate limit), Propose,
  LSP and reflection without auth; admin router has wildcard CORS; shard/Helm
  manifests publish 40402/40405.
- #1562 (new): inbound stream intake has no aggregate byte, concurrency or
  chunk budget (4096 entries × up to 256 MiB, 120 s TTL, uncapped connections).
- #1563 (new): Kademlia RPC is plaintext, unauthenticated and trusts the
  `sender` field; peer-table poisoning, arbitrary-endpoint dialing, discovery
  stall, amplifies #1378.
- #1564 (new): `Connections` vector is unbounded and cloned per add; handshake
  response registers unvalidated endpoints.
- #1378: `unreachable_peers` grows without limit.
- #1508: inbound stream cache sweep drops ACKed payloads still queued for
  restore; mid-stream sweep can truncate cached bytes.
- #1544: block-request handler reads/decompresses before a capacity or duplicate
  check; full outbound queue drops while returning `Ok(())`.
- #1575 (new): deploy ingress has no default concurrency/rate/term-byte bound;
  16 MiB bodies are verified and parsed before pool refusal.
- #1536, #1063: observer/bootstrap memory failures observed under transfer load
  (the #1537 retest recorded six OOMs on the 8 GiB observer and still did not
  isolate the cause). Report capture and unbounded retained state are the
  leading hypotheses, not confirmed causes: HAZOP H15 leaves causation open and
  the #1063 triage entry identifies no confirmed source.
- #1448: deploy-lifecycle settle walks back to the oldest open record; on a
  state-synced node LFB stalls for minutes and one node was OOM-killed.
- #1151, #1275, #1541, #1513, #1514, #1552: DAG insert/finalization/merge hold
  the global DAG write lock across I/O or repeat ancestry walks; tip reads and
  finality stall under load.
- #1566 (new): Protocol 7 `UNRUN` map grows without bound and is process-local,
  so block facts for old blocks depend on restart.

rholo counterparts that already exist: pre-allocation decompressed cap
(`comm/src/transport/stream_handler.rs:387-425`), aggregate stream budget
(`comm/src/transport/grpc_transport_receiver.rs:222-269,619-638`), mutual-TLS
Kademlia with sender binding and resolved-address guard
(`comm/src/discovery/grpc_kademlia_rpc_server.rs`), `MAX_CONNECTIONS = 1024`
and `CONNECT_ROUND_BUDGET = 30s` (`comm/src/rp/connect.rs:20,28`), typed stream
state (`shared/src/typed/stream.rs`, Law 132b), admission Law 86.

### R5 — Protocol 7 restore/sync liveness and trust

- #1388 and #1392: LFB stops advancing / validators stop after a finalized
  block on ca-canary (3/3 and 2/2 runs; logs withheld with maintainers).
- #1410 and #1539: a returning or lagging validator waits 120 s for each state
  root; the exporter answers `StoreItemsPrunedResponse` for an unexecuted root
  (`MissingNode`) regardless of its retention floor; the requester asks only
  the bootstrap and ignores the pruned reply.
- #1471: Protocol 7 restore bound 0 and pruned-block resends — cause on #1307
  intermediate commits, fixed at PR head.
- #1568 (new): the LFS block-request leg has no overall/no-progress deadline;
  after tuple-space sync a silent peer or non-skippable pruned key loops
  forever in `Initializing`.
- #1567 (new): ca-release/ca-canary lack the durable signing-record guard
  (#1372) — a restored validator can equivocate with its own block and be
  slashed.
- #1480/#1481 (on PR #1307 only): checkpoint import trusts bootstrap positions
  (gaps skip the chain check and switch off conservation audits) and accepts an
  execution record from any held block as citer. Not on the pinned refs, but P0
  if #1307 merges unfixed.
- #925: a restarted node asks only `--bootstrap` for the approved block before
  servers/discovery start and never rejoins when that peer is down.
- #1335: a state-export page without a history node loses its last leaf and
  the joiner accepts it (option (b) in #1334; option (a) remains in draft #1474).
- #1428: incomplete local state can cause `MissingNode` on observer restart.

Root causes: bootstrap-only trust and request routing; restore replay not
protocol-typed (Protocol 7 replay falls back to protocol-1 replay with
`seal_records = false` and a v6 `pre_state_hash` returning post-state — the
code-level detail behind #1410 and PR #1307); missing deadlines and typed
errors; large fixes unmerged; ca branches behind master's recovery hardening
(#1372, #1079 anchor proof).

### R6 — Evidence, claims and CI drift

- #1187: soak failures included a state check (6 `call` deploys returning
  None/empty par) that was never reproduced, passive failures from #1151, a
  host memory guard breach (harness fixed by #1520) and baseline/reporting
  defects fixed by #1395/#1545 (protocol-aware baseline). The six empty replies
  remain unexplained.
- #1188/#1230/#777: CbC claims are `pending` (buffer C7, deploy reconciliation
  tiers) or recorded against file hashes that have since changed
  (`CLAIM-PROTOCOL-7-VERDICT-001` recorded against an older
  `finalization_runner.rs`; 17–18 of 21 casper-buffer hashes drifted). #1188's
  C3 (dispatch-age bound) is implemented, but the claim is not closed.
- #1374: OCI host stalls stop ephemeral CI runners (infrastructure).
- #206, #473, #1260, #1213, #1527–#1532: formal coverage, post-merge
  obligations, soak/replay-pressure campaigns and maintainer acceptance work.
- #814, #833, #840, #1014, #1454–#1457: flaky/timeout tests and toolchain
  items. #840 is fixed on the pinned refs (`5dd13f03c7`) and stale open. 67
  FileIO/Consensus replay tests on master are `#[ignore]` and never run in CI
  even though journaling now appears wired (recorded as a P2 candidate, not
  filed here).
- #814's reported `AlreadyExists` could not be reproduced from current
  `BoundedFile` logic and looks tied to an old branch/macOS.

## 3. Issues already fixed or partially fixed on some refs (stale open state)

- **#1275, #1276** — fixed on ca-canary by #1501; ca-release still lacks it.
- **#1462** — fixed on master by #1463; ca-release/ca-canary still use `HashSet`
  iteration order.
- **#1513** — fixed on master by #1515; ca-release/ca-canary lack it.
- **#1419** — PASS on ca-canary `b7294a208` after #1487 (2026-12-29 retest);
  ca-release lacks #1487 and pre-#1487 shards have no migration.
- **#1471** — cause absent on pinned refs; introduced by #1307 intermediate
  commits and fixed at unmerged PR head `7f0df98a3`.
- **#840** — fixed on pinned refs (`5dd13f03c7`); stale open.
- **#1335** — option (b) merged in #1334; option (a) in draft PR #1474.
- **#1151** — partially addressed by #1152/#1210; awaiting soak proof.
- **#1480, #1481** — exist only on open PR #1307's branch and are unfixed
  there; they are not reachable on the three pinned refs.
- **#650** and the other P2/P3 triage rows have their per-issue status in `triage.md`.

## 4. Open issues rated P0/P1 in this triage (already tracked; not re-filed)

P0: #948 (persistent send to non-deterministic service cannot be replayed;
fix PR #1017 unmerged), #1151 (DAG insert lock hold; declared P0 in issue
comment, P1 by rubric).

P1: #424, #925, #1127, #1335, #1373, #1388, #1392, #1410, #1417, #1419, #1427,
#1428, #1448, #1451, #1452, #1453, #1471, #1480, #1481, #1508, #1518, #1536,
#1539, #1540, #1544, #1548, #1554.

Per-issue rationale is in `triage.md` in this directory.

## 5. New issues filed from this audit

All were verified by direct code reading and de-duplicated against open and
closed issues/PRs; none restates an existing open issue.

| Issue | Priority | Finding | Relation to existing issues |
|---|---|---|---|
| #1561 | P0 | Inbound compressed stream restores to uncapped header-declared length (remote OOM) | adjacent #1508/#1544 |
| #1570 | P0 | Privileged gRPC/admin APIs bind 0.0.0.0 and are unauthenticated; `api-server.host` ignored | no match |
| #1562 | P1 | Inbound transport stream intake lacks aggregate byte/concurrency/chunk bounds | adjacent #1508/#1544 |
| #1563 | P1 | Kademlia RPC plaintext/unauthenticated; peer-table poisoning and arbitrary dialing | amplifies #1378; adjacent #925 |
| #1564 | P1 | Connections table unbounded; handshake response registers unvalidated endpoints | adjacent #1378 |
| #1565 | P1 | Protocol 7 v6 validation updates attestation tally before validation completes | adjacent #1413/#1497/#1538 |
| #1566 | P1 | Protocol 7 process-global unrun-envelope map grows without bound | distinct from #1063/#1536/#1419 |
| #1567 | P1 | ca-release/ca-canary lack the signing-record guard; restored validator can re-sign and be slashed | closed #1062 fixed on master only |
| #1568 | P1 | LFS block-requester leg has no overall/no-progress deadline | distinct from #1471 |
| #1569 | P1 | Floor containment/settled-rejection guard blind to persisted failed-precharge effects | extension of #1427 |
| #1571 | P1 | Protocol 7 exploratoryDeploy/non-v6 runtimes run with `seal_records` off | same family as #1452/#1540 |
| #1572 | P1 | Match-case guard evaluation uncharged and clones bound values per reference | overlaps #1540/#1450 |
| #1573 | P1 | ca-release/ca-canary lack the deferred-value state-export fix (#1506) | closed #1503 fixed on master only |
| #1574 | P1 | `max-number-of-parents` is node-local config used in consensus validity | design doc TASK-025-9 |
| #1575 | P1 | Deploy ingress has no default concurrency/rate/term-byte bound | distinct from #1106 |

P2/P3 candidates found by the same review (e.g. the ignored FileIO replay
tests, `UNRUN` cache race, outbound stream-cache sweep, `/api/ready` side flag,
equivocation side-effect indexing, unbounded `v6_executor_state` LMDB rows,
Kademlia dial budget, snapshot/WAL dormant trust chain) are recorded in the
per-cluster reports; the 17 confirmed findings are filed together in tracking issue #1579.

## 6. What the rholo comparison shows

rholo's law register and typed kernel already name most of these failure
classes, and rholo's Rust witnesses already implement several of the missing
safeguards: pre-allocation decompressed cap (Law 132b boundary), aggregate
stream budgets, mutual-TLS Kademlia with identity binding, `MAX_CONNECTIONS`
and a connect-round budget (Law 86), typed `MergeResult`/settlement tables
(Laws 126, 133), the durable signing record (Law 122), typed phase state with
named reasons (Law 132a) and a typed stream window. f1r3fly master has adopted
some of this (durable `SigningRecord`, `CommitRefusal` variants) and all three
pins enforce the dispatch-age bound (`READY_AGE_LIMIT_DISPATCHES = 32`,
`dependency_tracker.rs:15,299`), but the ca release-train branches lack the
signing record, and Protocol 7's parallel envelope execution and
merge-conflict receipts depart from Laws 126/133a. The
practical gap is less a missing idea than (a) branch divergence, and (b) local
fixes that do not land in the shared boundary or typed state.

## 7. Recommended order of work

1. **Forward-port master safety/recovery fixes to `ca-release` and
   `ca-canary`** before the next Protocol 7 release: #1372 signing
   record/validator recovery (#1567), #1463 (#1462), #1515 (#1513),
   #1506/#1503 (#1573), and the anchor-proof hardening (#1079). Separately
   promote to `ca-release` the fixes already on `ca-canary`: #1501
   (#1275/#1276) and #1487 (#1419) — both merged on `ca-canary` and absent
   from `master`. Both CA pins also enforce `READY_AGE_LIMIT_DISPATCHES = 32`
   (`casper/src/rust/blocks/ingest/dependency_tracker.rs:15,299`). Add a
   branch-fix matrix to issue triage.
2. **Do not merge PR #1307 until #1480 and #1481 are fixed** with negative
   controls; close #1471 only when the fix is merged.
3. **Make protocol semantics typed.** Derive seal/guard semantics from the
   active protocol (one witness at runtime construction; #1540/#1452/#1571),
   move `observe_block` after all validation checks (#1565), source
   `max-number-of-parents` from chain state or hard-fail on mismatch (#1574),
   and use one total metered guard decision (#1572).
4. **Bound and authenticate shared boundaries:** decompressed length cap
   (#1561), aggregate stream budget (#1562), mTLS Kademlia (#1563), connection
   cap and endpoint validation (#1564), gRPC bind/auth (#1570), default deploy
   ingress limit (#1575), LFS block deadline (#1568), `UNRUN` bound (#1566).
5. **Make state accounting total:** include or revert failed-precharge effects
   (#1569/#1427), add a reason-carrying rejection ledger, and make
   settlement/receipt status total (#1417/#1548/#424).
6. **Fix evidence hygiene:** recomputing CbC digests detects drift but does not
   renew a claim — under the binding acceptance rule
   (`docs/Glossary.md#binding-acceptance`) a changed accepted artifact returns
   the claim to pending: preserve the historical record, rerun the affected
   checks and obtain fresh acceptance where required (#777/#1230/#1188). On the
   release pin `CLAIM-PROTOCOL-7-VERDICT-001` records `c8e3ea…` for
   `finalization_runner.rs` while the file hashes to `6a5ee6…`; the buffer
   claim needs a decision on C7 (#1188/#1230). Close stale issues
   (#1275/#1276/#1462/#1513/#1419/#840/#1471/#1335), run the ignored FileIO
   replay tests, and keep soak baselines protocol-aware (#1187/#1545).

## Non-claims and limits

Static code review at the three pinned refs; no f1r3fly build, node, test or
traffic was run. Priorities are proposals, not maintainer decisions. #1388 and
#1392 have their reproduction logs withheld by maintainers, so their root cause
is not established here. #1480/#1481/#1471 relate to code on the unmerged PR
#1307 branch, not the pinned refs. This document is the text filed as issue #1577. The full 93-row triage
(`triage.md`), combined HAZOP worksheets (`hazop.md`), rholo comparison
(`rholo-comparison.md`), per-cluster reports (`findings/`) and the 15 new
findings (`new-findings.md`) are in this directory.
