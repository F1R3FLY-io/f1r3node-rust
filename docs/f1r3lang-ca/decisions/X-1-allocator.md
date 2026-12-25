# X-1-allocator: an allocator experiment on the harness binary

Branch `f1r3lang-ca/X-1-allocator`, cut from `f1r3lang-ca/M-all` at
`c61affd28` with the scripts of `f1r3lang-ca/T-5-compare` merged. Session
B. An experiment: **this branch is not to be merged into a work branch.**
This file cites no Glossary anchors. The STE Check and the reference
checker were not run. No time was taken or kept in the session workspace.

## What was built

- `rholang/Cargo.toml`: an optional dependency `mimalloc` (0.1, locked at
  0.1.52 with `libmimalloc-sys` 0.1.49 in `Cargo.lock`), and a feature
  `bench-mimalloc = ["dep:mimalloc"]`, off by default.
- `rholang/src/bin/bench_par_scaling.rs`: under that feature, mimalloc is
  the global allocator of this binary. No library code names it, and no
  other binary.
- `scripts/bench/scaling/run-x1-alloc-imac.sh`: builds the harness twice
  (system allocator; mimalloc), then runs the three T-2 cells at 1 and 10
  threads, stages on, in rounds: one repetition of each allocator after one
  warm-up, the two one after the other, the first changing every round.
  One CSV with first columns `allocator` and `round`.

Nothing in the node is changed.

## Decisions

1. **mimalloc, not jemalloc.** One C file set built by `cc`, no configure
   step, and it builds on macOS and Linux alike. jemalloc's build runs
   `autoconf` and `make`.
2. **The dependency is in `rholang`'s manifest**, because the harness
   binary is a binary of that crate and a binary cannot have dependencies
   of its own. It is optional and no default feature turns it on: without
   `bench-mimalloc` the crate graph of `rholang` has no mimalloc (checked
   with `cargo tree`). It stays off every work branch by this branch not
   being merged; the `Cargo.lock` of this branch is the only lock file
   that names it.
3. **Both binaries have the lock probes**, as the T-2 runs had, so the
   rows compare with the earlier ones.

## Counts

Debug build with `bench-mimalloc`: the `--counts` rows of none x number,
behavioral x monoid3 and none x regex on distinct channels at 64 COMMs are
equal to M-base's, the two hashes included. The binary with the feature
holds the symbols of mimalloc (`mi_malloc`, `mi_free`); the binary without holds none.

## To run

From a clean checkout of this branch:

```
scripts/bench/scaling/run-x1-alloc-imac.sh
```

## What was run and what was only read

Run: the debug build with `"f1r3lang-ddl bench-mimalloc"`; the three
count rows above; the wrapper with `--bins` on two debug binaries at 16
COMMs (48 rows of 57 fields, times discarded); `cargo tree` with and
without the feature.

Not run: the wrapper's build step; a release build; a build with
`"f1r3lang-ddl scaling-probes bench-mimalloc"`; any kept timed run; any
build on macOS.
