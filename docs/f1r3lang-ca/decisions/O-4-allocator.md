# O-4-allocator: decisions

Base: `4a884af60`. Ruling from Meredith, 25 Dec: mimalloc becomes the allocator of the node,
as a build option that is on by default.

This record cites no Glossary anchors. The STE Check and the reference checker were not run.

## What changed

| File | Change |
| --- | --- |
| `node/Cargo.toml` | Feature `mimalloc` in the `default` set. Optional dependency `mimalloc = "=0.1.52"`, default features off. |
| `node/src/main.rs` | `#[global_allocator]` behind `cfg(feature = "mimalloc")`. |
| `Cargo.lock` | `mimalloc 0.1.52` and `libmimalloc-sys 0.1.49`, with checksums. |
| `deny.toml` | `libmimalloc-sys@0.1.49` added to `allow-build-scripts`. |

## Decisions

1. The allocator is set in `node/src/main.rs` only. The `node` library does not set it.
   No other workspace crate depends on `node` or on mimalloc.
2. The version is pinned in two places: `=0.1.52` in the manifest and the checksums in `Cargo.lock`.
3. `deploy-queue`, `rholang-cli`, the `rspace++` binary and the bench binaries keep the system allocator.
   The order names the node binary. `deploy-queue` ships in the same image; adding it is a separate decision.
4. `deny.toml` lists each crate that has a build script. `libmimalloc-sys` has one, so the list gets one entry.
   cargo-deny was not run here. The CI maintainers own this file: they must confirm the entry.
5. The counts comparison needs the measuring harness, which is not on `4a884af60`.
   It is on `f1r3lang-ca/M-O-4` (`20deba13188d9f61ea8ef2420f4e0a390bee32c2`): this branch, the T-5 harness merged,
   and a `bench-mimalloc` feature for the harness binary only. `M-O-4` is not for merge.

## Which binaries set a global allocator

| Binary | Allocator |
| --- | --- |
| `node` | mimalloc with default features; the system allocator with `--no-default-features` |
| `deploy-queue`, `rholang-cli`, `rspace++`, 6 bench binaries, `fuzz`, `scripts/casper-soak` | none set |
| 4 integration tests (`node`, `rspace++`, `rholang`, `block-storage`) | each its own counting allocator, as before |

No library sets a global allocator.

## Checks run (debug builds, this workspace)

| Check | Result |
| --- | --- |
| `cargo build -p node --bin node` | builds; 9 `mi_malloc`/`mi_free` symbols; `--version` runs |
| the same with `--no-default-features` | builds; 0 mimalloc symbols; `--version` runs |
| the same with `--features f1r3lang-ddl` | builds; 9 mimalloc symbols; `--version` runs |
| `cargo check` with `--no-default-features --features f1r3lang-ddl` | passes |
| `cargo check -p node --test prometheus_upkeep_memory` | passes |
| `cargo tree -p node -e normal` | mimalloc present |
| the same with `--no-default-features`, with and without `f1r3lang-ddl` | 0 lines with mimalloc |
| `cargo tree --workspace -i mimalloc` | only `node` depends on it |
| 25 distinct cells, 1 and 2 threads, 64 COMMs (regex 16), harness with each allocator | all 50 rows equal: counts, event-log hash, ledger hash. 42 rows fire; the other 8 are the 4 cells that do not fire on base |

Not run: a release build, a node that serves a shard, the Docker build, a cross build, cargo-deny,
the supply-chain scanner, the pre-push gate, rustfmt, any timing.
The counts comparison is of the harness binary on `M-O-4`, not of the node binary.

## Toolchain the C build asks for

`libmimalloc-sys` compiles the C sources that are inside the crate, with the `cc` crate.
It needs no cmake and no network at build time. The object code is linked into the binary; the image needs no new runtime library.

- Build host: a C compiler that `cc` can find (gcc or clang on Linux, the Xcode command line tools on macOS).
  15 packages in `Cargo.lock` already need one (`aws-lc-sys`, `blake3`, `lmdb-master-sys`, `ring`, `tree-sitter` and others),
  so a host that builds the node today needs nothing new.
- Cross builds: a C compiler for the target. `node/Dockerfile` already installs gcc and g++ for x86_64 and aarch64 and builds with `xx-cargo`.
  `Cross.toml` uses the cross-rs images, which hold one.
- Release pipeline: `node/Dockerfile` runs `cargo fetch --locked`, then builds `--frozen` with no network and default features.
  The image will use mimalloc. The updated `Cargo.lock` puts both crates in the fetch layer.
- Licence: both crates are MIT, which `deny.toml` allows.
- To ship the system allocator: `--no-default-features` on the `node` package. `node` had no default features before this change.

Read only, not run: the Dockerfile, `Cross.toml`, `deny.toml`, `supply-chain/policy.toml`, the build script of `libmimalloc-sys`.
