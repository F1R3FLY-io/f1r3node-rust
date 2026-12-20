# The repository's gates on the f1r3lang-ca line

Written by Session B on 2026-12-19, at integration `0fe7a26`. This log cites
no Glossary anchors. The STE Check and the reference checker are not in this
repository; they are Meredith's to arrange.

## 1. What the pre-push gate runs

Read from `.githooks/pre-push`. The gate was not run whole. It starts four
groups at the same time and waits for all four. With no variables set, the
commands are these, from the repository root.

Before the groups: `ulimit -n 65536`, and on macOS it removes the user's
leaked SysV semaphore sets. It takes a host-wide lock
(`$TMPDIR/f1r3node-pre-push.lock.d`). It stops at once if `cargo nextest` is
not installed.

**Group 1, clippy.** Limit 600 seconds.

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

**Group 2, the soak-charts crate** (`scripts/soak-charts/Cargo.toml`).

```bash
cargo fmt --manifest-path scripts/soak-charts/Cargo.toml -- --check
cargo clippy --locked --manifest-path scripts/soak-charts/Cargo.toml --all-targets -- -D warnings
cargo deny --manifest-path scripts/soak-charts/Cargo.toml --all-features check advisories bans licenses sources
cargo nextest run --locked --manifest-path scripts/soak-charts/Cargo.toml
```

The `deny` line is skipped when `cargo-deny` is not installed.

**Group 3, the CI scripts.** They fail at once without `ruby` and `jq`.

```bash
bash .github/scripts/check-workflow-invariants.sh
.github/scripts/test-pre-push-hook.sh
bash .github/scripts/test-ci-stack-gate.sh
.github/scripts/test-release-train.sh
.github/scripts/test-release-workflows.sh
```

**Group 4, the tests.** One crate after another, in this order, each with a
limit of 600 seconds, and 3,600 for `casper`.

```bash
for crate in crypto shared models graphz block-storage rspace_plus_plus \
             comm rholang casper node deploy-queue; do
  cargo nextest run --release -p "$crate" --no-tests=pass
done
```

What is needed installed:

| Tool | For | In this workspace |
| --- | --- | --- |
| Rust 1.97.0 with `clippy` and `rustfmt` (`rust-toolchain.toml`) | all | yes |
| `protoc` | building the crates | yes |
| `cargo-nextest` (`cargo install cargo-nextest --locked`) | groups 2 and 4 | no |
| `cargo-deny` | group 2, optional | no |
| `ruby`, `jq` | group 3 | yes |
| GNU `timeout` | every step | yes |

Three things to know before running it for this work:

- **The gate does not turn on `f1r3lang-ddl`.** Every command uses default
  features, so it builds and tests the canary's code, not f1r3lang. To gate
  this work, run group 1 and the `rholang`, `casper` and `node` lines of
  group 4 a second time with `--features f1r3lang-ddl`.
- **It is a release build under nextest.** Nextest runs each test in its own
  process and reads `.config/nextest.toml`, which gives some timing-sensitive
  tests the whole machine. A result from `cargo test` in a debug build, as in
  the batches of `E2E.md`, is not the same measurement.
- **It skips doctests**, as `DEVELOPER.md` says.

## 2. The clippy step, run

Run at integration `0fe7a26` with Rust 1.97.0, exactly as the gate invokes it,
and once more with the feature:

```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --all-targets --features f1r3lang-ddl -- -D warnings
```

**Both fail.** Each stops at the first crate, `crypto`, on a line that is in
the base. So the gate's clippy step fails on base `8c96f71` too, with this
toolchain; that was not run on the base, it follows from the line being
there.

To see every finding, each was run again without `-- -D warnings`, which
lists warnings and does not stop. Under the gate each of these is an error.

### In the base (not this work)

| File and line | Finding |
| --- | --- |
| `crypto/src/rust/hash/blake2b512_random.rs:245` | redundant reference in `println!` argument |
| `casper/src/rust/merging/conflict_set_merger.rs:221` | iterating a map's keys |
| `casper/src/rust/validate.rs:953` | redundant reference in `format!` argument |
| `casper/tests/helper/test_node.rs:1008`, `1009`, `1010` | explicit `.into_iter()` in an argument |
| `node/src/rust/api/lsp_grpc_service.rs:268` | unneeded patterns before `..` |
| `rholang/src/rust/interpreter/io/mode.rs:156` | can be a byte string |

Eight findings in six files. All eight appear with and without the feature.

### In this work

The owner is read from the commit that wrote the line.

| File and line | Finding | Count | Commit | Owner | Seen with |
| --- | --- | --- | --- | --- | --- |
| `rho-pure-eval/src/eval.rs:162`, `188` | `clone` on a `Copy` type | 2 | `7fceded` (W-2) | Session C | default and feature |
| `rholang/src/rust/interpreter/f1r3lang_ddl.rs:15`, `20` | the `Err` variant is at least 128 bytes | 2 | `21fa156` (P1-ddl-dep) | Session B | feature |
| `rholang/tests/f1r3lang_holes.rs:297` | `clone` to make a slice from a reference | 1 | `4331f2f` (O-5-sorts) | Session D | feature |
| `rholang/tests/f1r3lang_oslf.rs`, 19 lines from `553` to `703` | `clone` to make a slice from a reference | 19 | `327f8d0` (O-5) | Session D | feature |
| `rholang/tests/where_condition_spec.rs:368` | `clone` on a `Copy` type | 1 | `c448168` (O-5 on the node) | Session D | feature |

Twenty-five findings in five files. None is fixed here.

Session B's two are `parse_module` and `parse_theory`, which return
mettail-elab's `Diag` by value. Ruling of 2026-12-19: the lint is allowed on
those two functions, and the error is not boxed. The reason: the size is that
of mettail-elab's own error type, and boxing it would change two functions
other sessions call. After the change, clippy on the `rholang` library with
the feature reports only the base's finding in `io/mode.rs`.
