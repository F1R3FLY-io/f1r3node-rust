# Cold-Store Compression Review Evidence

Status: current source-bound checks, with maintainer acceptance pending.
Claim: [CLAIM-RSPACE-COLD-COMPRESSION-001](../claims/rspace-cold-store-compression.md).
Review: [PR 1195 findings](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1195#issuecomment-7282857314).

The checked working tree starts from `412d4a3de4039fd81e1694b4884694c3469abdbb` and includes the uncommitted review changes.
Use the [source manifest](runs/cold-store-compression-20261130/sources.sha256) for exact identities, not the base commit alone.
The base is available through `git show 412d4a3de4039fd81e1694b4884694c3469abdbb`.
The earlier [live-shard record](cold-store-compression-2026-11-26.md) remains historical evidence.
No shard was started, restarted, or modified during this review validation.

## Review Disposition

| Finding | Change or evidence | Remaining limit |
| --- | --- | --- |
| 1. Shared decoder budget | Concurrent checkpoint, replay, and export measurements, plus permit-wait metrics | No deadline or fairness guarantee was added. Performance acceptance remains a maintainer decision. |
| 2. Disabled-mode cost | Removed raw-read timer and histogram calls. Compared disabled mode with an unwrapped control. | Generic writes still validate hashes. The measurements do not establish a production latency budget. |
| 3. Missing current CbC records | Fresh source-bound model, kernel, and Rust checks. Pending records for both repository files. | Rust refinement and named maintainer acceptance remain pending. No waiver was created. |
| 4. Conditional-insert race | Atomic single-key insertion, with one `NO_OVERWRITE` transaction for LMDB batches | Other backends have no new multi-key atomicity guarantee. |
| 5. Unknown size reported as zero | Return `usize::MAX` from the infallible method. Keep the fallible API for exact sizes. | The sentinel is not a measured physical size. |
| 6. One-value deletion model | Select and retain either expected canonical value | The model remains an abstraction of the Rust adapter. |
| 7. OpenSSL runtime libraries | Copy the linked OpenSSL library versions. Test 1.1, 3, and missing dependencies. | No fresh validation image was launched. |
| 8. Literal live results | Derive the report from workload, state, finality, container, and inventory observations | Fixture tests cover the report writer. Historical live reports were not rewritten. |
| 9. Empty percentile input | Return a zero-sample distribution and test empty input | Empty samples are not a performance result. |
| 10. Missing proof inventory | Include the cold-store Rocq directory and reject proof or project drift | Receipt tests use isolated fixtures. |
| 11. Ineffective declaration checks | Explicitly reject prohibited declarations in both runners | This is not a complete Coq source parser. Kernel and assumption checks remain required. |
| 12. Missing producer identity | Include `history_repository_impl.rs` in both manifests. Reject source drift during the focused formal run. | Source hashes identify inputs but do not prove Rust refinement. |
| 13. Unexpected TLC errors | Reject any additional unexpected error line in a negative-control log | A named counterexample and exit code 12 remain required. |

## Performance Method

The [workload benchmark](../../rspace++/examples/cold_store_workloads.rs) runs actual RSpace checkpoint, replay, and exporter paths in release mode.
It compares three modes in the same binary: an unwrapped repository, compression disabled, and compression enabled.
The unwrapped mode isolates adapter cost. It is not a build of an older `dev` revision.
The benchmark does not change the production repository factory.

Each worker owns a separate memory or LMDB store. All codecs share the production process-wide budget.
Stores are prepared before workers start together. Each contains eight persistent continuations with repetitive 64 KiB bodies.
Each iteration exports those rows, replays eight matching produces, and checkpoints eight fresh continuations.
Replay roots and canonical exports must match. Final checkpoint roots must match across modes, workers, and backends.
LMDB uses normal durable transactions, not no-sync flags.

The benchmark runs three rounds with rotated mode order and 1, 2, 4, and 8 workers.
Each worker contributes 16 measured iterations after two warmup iterations.
The table gives the median of three per-round p95 values, in milliseconds.
Permit metrics also include warmup operations. The debug metrics recorder is enabled for every mode.
Host scheduling, CPU frequency, filesystem caching, and unrelated host workloads are not controlled.
The [full workload report](runs/cold-store-compression-20261130/workloads.json) retains all 72 cases, tails, roots, sizes, and wait samples.

| LMDB workers | Mode | Checkpoint p95 ms | Replay p95 ms | Export p95 ms |
| --- | --- | ---: | ---: | ---: |
| 1 | Unwrapped | 14.766 | 10.790 | 1.261 |
| 1 | Disabled | 10.169 | 11.308 | 1.045 |
| 1 | Compressed | 9.842 | 13.535 | 2.642 |
| 2 | Unwrapped | 13.727 | 13.543 | 1.315 |
| 2 | Disabled | 14.354 | 11.030 | 1.322 |
| 2 | Compressed | 12.419 | 12.789 | 2.166 |
| 4 | Unwrapped | 18.952 | 15.009 | 1.340 |
| 4 | Disabled | 17.793 | 13.537 | 1.338 |
| 4 | Compressed | 15.226 | 11.358 | 2.164 |
| 8 | Unwrapped | 25.776 | 16.658 | 1.369 |
| 8 | Disabled | 23.761 | 16.219 | 1.384 |
| 8 | Compressed | 21.634 | 15.598 | 3.635 |

The longest measured permit wait was 11.374 ms on LMDB and 17.858 ms on memory stores.
No wait occurred with one or two workers. Waits occurred with four and eight workers.
These finite runs do not establish a maximum wait time or scheduler fairness.
No timeout was added because turning ordinary contention into storage errors needs a separate recovery design.
The operation and scratch limits remain two and 64 MiB respectively.

Compression reduced prepared value bytes by 99.24% for this deliberately repetitive workload.
This figure excludes keys, LMDB pages, free pages, and environment metadata.
It does not predict production savings or measure process memory.
Writes can still select raw storage when codec scratch is busy.

Disabled-mode results are mixed, not a universal improvement.
At eight LMDB workers, disabled replay p95 was 16.219 ms versus 16.658 ms unwrapped. Export p95 remained approximately 1.38 ms.
At eight memory workers, disabled replay p95 was 19.324 ms versus 9.841 ms unwrapped.
The latter result prevents a general no-regression claim. This instrumented run does not isolate its cause.
A controlled latency budget and representative corpus remain required before production rollout.

## Generic Store Costs

The [codec benchmark](../../rspace++/examples/cold_store_compression.rs) measures generic writes separately from private checkpoint writes.
It uses 64 samples, four warmup iterations, and rotated mode order.
The three reports are [run 1](runs/cold-store-compression-20261130/codec-1.json), [run 2](runs/cold-store-compression-20261130/codec-2.json), and [run 3](runs/cold-store-compression-20261130/codec-3.json).
The table gives the median of their p50 values in microseconds.

| Repetitive continuation body | Unwrapped put | Disabled put | Unwrapped get | Disabled get | Compressed get |
| --- | ---: | ---: | ---: | ---: | ---: |
| 64 KiB | 0.091 | 62.263 | 2.396 | 1.349 | 165.685 |
| 1 MiB | 0.661 | 992.740 | 374.229 | 58.544 | 2712.166 |

Generic writes still hash the complete canonical input once. The unwrapped memory store accepts an owned buffer without validation.
These put timings exclude caller allocation and copying, so their ratio is not a checkpoint-throughput estimate.
The unwrapped `get_one` implementation clones its result again. The adapter avoids that extra clone.
Compressed reads retain both integrity checks. Their cost is not attributed solely to LZ4.
The private checkpoint path still reuses its producer's hash and performs no additional leaf-hash validation.

## Verification Scope

The [formal report](runs/cold-store-compression-20261130/formal/report.json) records the fresh positive model and five expected defect counterexamples.
Coq 8.16.1 compiled and kernel-checked 16 theorems. All 16 assumption reports were closed under the global context.
The focused runner checks source hashes before and after verification.
Both repository files and the trusted checkpoint producer are included.
The [formal source manifest](runs/cold-store-compression-20261130/formal/sources.sha256) identifies that run.
The positive model explored 2,156 distinct states from 27,651 generated states, with no pending states or invariant failures.
The [kernel log](runs/cold-store-compression-20261130/formal/coqchk.txt.gz) and [assumption audit](runs/cold-store-compression-20261130/formal/assumptions.txt) preserve the proof results.

| Check | Result |
| --- | --- |
| [Complete RSpace suite](runs/cold-store-compression-20261130/rust-tests.txt) | 548 passed, seven ignored |
| [Example tests](runs/cold-store-compression-20261130/example-tests.txt) | Seven passed |
| [Formal receipt fixtures](runs/cold-store-compression-20261130/test-check-formal-gate.txt) | Positive cases and 55 refusal controls passed |
| [Focused runner fixtures](runs/cold-store-compression-20261130/test-check-cold-store-compression.txt) | Producer binding and 16 refusal controls passed |
| [Validation helper fixtures](runs/cold-store-compression-20261130/test-cold-store-compression-helpers.txt) | OpenSSL versions, dependency errors, observed reports, and health refusals passed |
| RSpace Clippy | All targets passed with warnings denied |
| Node library build check | Passed |

Counts describe test executions, not unique test functions across integration targets.
The compact-copy test returns early when `mdb_copy` is unavailable, as it was on this host.
Cargo includes that early return in its pass count. No compact-copy execution is claimed.
The full repository formal gate and a fresh live shard were not run.

The model, abstract proof, and source-bound Rust tests are separate forms of evidence.
They do not prove the byte parser, LZ4 implementation, full Rust refinement, decoder fairness, or crash recovery.
The [claim](../claims/rspace-cold-store-compression.md) retains these limits.
The mandatory integration ledgers therefore remain pending, rather than claiming discharge or maintainer acceptance.
The [factory ledger](rspace-src-rspace-history-history-repository-rs.md) and [producer ledger](rspace-src-rspace-history-history-repository-impl-rs.md) identify their current source and claim hashes.

## Reproduction

Use the repository toolchain and a compatible `protoc`:

```bash
cargo build --locked --release -p rspace_plus_plus \
  --example cold_store_compression --example cold_store_workloads -j 2
scripts/ci/run-tests.sh target/release/examples/cold_store_compression --synthetic
scripts/ci/run-tests.sh target/release/examples/cold_store_workloads
scripts/ci/run-tests.sh cargo test --locked -p rspace_plus_plus -j 2
scripts/ci/run-tests.sh cargo test --locked -p rspace_plus_plus --examples -j 2
scripts/ci/run-tests.sh bash scripts/ci/test-check-formal-gate.sh
scripts/ci/run-tests.sh bash scripts/ci/test-check-cold-store-compression.sh
scripts/ci/run-tests.sh bash scripts/validation/test-cold-store-compression-helpers.sh
TLA_TOOLS_JAR=/absolute/path/tla2tools.jar \
  scripts/ci/run-tests.sh bash scripts/ci/check-cold-store-compression.sh
```

The focused formal runner requires Coq tools on `PATH` or an isolated tool container through `COLD_COMPRESSION_ROCQ_CONTAINER`.
This review used a temporary proof-tool container. It did not open shard databases or run a node.
No default-on change, older-binary rollback, or new waiver follows from these checks.
