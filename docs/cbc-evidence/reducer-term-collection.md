# Reducer term collection verification

The [reducer tests](../../rholang/src/rust/interpreter/reduce.rs) check
the [term collection claim](../claims/reducer-term-collection.md).
The source before the change is `efe7471913a4507fb54317ce8fdd8c98cdd6216b`.
The SHA-256 digest of the candidate `reduce.rs` is
`d65eb881ef1bb728e9508e5718b5284d86434028d6e586e583b9c8450cc02193`.

## Rust tests

The empty cases cover a missing body and 1,024 ignored literals. The
mixed case checks the fields in dispatch order against the original
`Par`. It distinguishes two sends with different persistence flags.
The count cases mix inactive expressions with 1, 256, 257 and 32,767
active terms. For 32,768 terms the test checks the error message and
unchanged work counters.

The pinned toolchain passed these checks. All four selected tests passed.
The filter excluded 1,424 other tests in this test binary.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-targets -- -D warnings
bash scripts/ci/run-tests.sh cargo test --release --locked -p rholang --lib collect_eval_terms_tests -- --nocapture
```

## Sequence comparison

A separate release experiment compared the original collection
expression from `DebruijnInterpreter::eval_inner` with the candidate
`collect_eval_terms`. The experiment used the same
[`GeneratedMessage` type](../../rholang/src/rust/interpreter/util/mod.rs)
and model types for both functions. All 16,391 inputs gave equal
lengths, variants and payloads at each index.

- For each of the seven categories, vary the count from zero through
  three. This gives 16,384 combinations.
- Vary send persistence, receive and new binding counts, match targets,
  conditions and bundle bodies by index.
- Alternate variable and method expressions. Interleave integer literals
  and expressions with no body.
- For each count of 255, 256, 257, 32,766, 32,767 and 32,768, use one
  variable and fill the other active positions with sends. Include
  102 inactive expressions.
- Use 4,096 ignored integer expressions in the last case.

## Allocation measurements

The standalone experiment used `rustc --edition=2021 -C opt-level=3 -C target-cpu=native`
with the release libraries. A counting allocator delegated to `System`
on one thread. It counted calls to `alloc`, `alloc_zeroed` and `realloc`.
Each measurement started after input preparation. The experiment passed
the output through `black_box` and read the counters before it dropped
the output. All 51 repetitions of each row gave the same counts.

| Input | Calls before | Calls after | Requested bytes before | Requested bytes after |
| --- | ---: | ---: | ---: | ---: |
| Empty | 1 | 0 | 168 | 0 |
| One send | 3 | 1 | 4,048 | 776 |
| One new binding | 3 | 1 | 4,048 | 776 |
| One send and one receive | 4 | 1 | 4,824 | 1,552 |
| One term in each category | 9 | 1 | 14,136 | 5,432 |
| Three terms in each category | 11 | 1 | 60,696 | 16,296 |
| 257 sends | 3 | 1 | 399,032 | 199,432 |

Requested bytes include the new size for each reallocation. They measure
cumulative allocation requests. The experiment isolates term collection
from scheduling, contract execution and storage. It does not measure
the duration of [block proposal](../Glossary.md#block-proposal) or
[block validation](../Glossary.md#block-validation).
