---
task: parsing-cost-admission
branch: issue-1393
base_commit: a649a13b6
claim: CLAIM-DEPLOY-PARSE-ADMISSION-001
handoff_status: pending-maintainer-acceptance
next_steps:
  - The maintainer reviews the admission check and the record, and accepts or rejects the record in the pull request for issue 1393.
  - After acceptance, record the acceptance and set the record status to discharged.
---

# Deploy admission refuses a term that its phlo limit cannot parse

## Problem

Issue #1393: on protocol 7, admission accepted a deploy whose term costs more phlo to parse than the phlo limit of the deploy. Parsing costs 1 phlo for each byte of the term (`parsing_cost` in `rholang/src/rust/interpreter/accounting/costs.rs`). Such a deploy always runs out of phlo during parsing. Its sender pays the full phlo limit, and the deploy has no result.

## Change

- `admit_deploy` in `casper/src/rust/engine/multi_parent_casper/block_admission.rs` calls `parsing_cost_refusal` after the shard phlo cap check, the duplicate checks, and the eviction check. The call is before the pool capacity check, the parser, and the pool write.
- `parsing_cost_refusal` compares `parsing_cost(term)` with the phlo limit of the deploy:
  - If the cost is more than the limit, admission refuses the deploy with a `ParsingError` whose text starts with `phlo_limit_below_parsing_cost:`. The text gives the cost and the limit.
  - If the cost is also more than the shard maximum phlo limit, the text tells the sender to split the term. If the cost equals the maximum, the text says that the maximum covers parsing and leaves no phlo for execution. Otherwise, it tells the sender which phlo limit to set.
- The check uses the same function that the interpreter charges, so admission and execution use the same cost.
- The change reuses `DeployError::ParsingError`, so the HTTP API returns 400 `rholang_bad_term`. `casper/src/rust/casper.rs` does not change.
- `multi_parent_casper_should_fail_when_deploying_with_insufficient_phlos` in `casper/tests/batch1/multi_parent_casper_deploy_spec.rs` used the term `Nil` with phlo limit 1. Admission now refuses that deploy before it reaches a block. The test now uses a term that the phlo limit can parse and that runs out of phlo during execution.

## Tests

- Unit tests in `block_admission.rs`:
  - `admission_refuses_a_term_that_its_phlo_limit_cannot_parse`
  - `a_parsing_cost_equal_to_the_cap_gets_advice_that_the_cap_allows`
  - `parsing_cost_refusal_counts_bytes_not_characters`
- Regression tests in `casper/tests/multi_node/v6_order_then_execute.rs`: `a_deploy_that_cannot_pay_for_parsing_its_term_is_refused_at_admission` and `a_known_deploy_that_cannot_pay_for_parsing_keeps_its_duplicate_and_eviction_answers`.

Mutation checks. Each mutant was applied to the source, the tests were run, and the source was restored and compared with `cmp`:

| Mutant | Result |
| --- | --- |
| The `parsing_cost_refusal` call removed from `admit_deploy` | The regression test fails |
| `<` in place of `<=` in the cost comparison | 2 unit tests fail |
| Characters in place of bytes | 1 unit test fails |

## Results

| Command | Result |
| --- | --- |
| `cargo clippy -p casper --all-targets -- -D warnings` | Clean |
| `cargo test -p casper --lib` | 1057 passed, 1 ignored |
| `cargo test -p node --lib` | 518 passed |
| `cargo test -p casper --test mod` filtered to `batch1::multi_parent_casper_deploy_spec` and `multi_node::v6_order_then_execute` | 37 passed |
| `cargo test -p casper --test mod` with 48 threads | 1485 passed, 23 ignored, 2 failed |

The 2 failures of the full run are `api::state_query_reads_spec::state_query_reads_the_verified_body_once` and `api::state_query_reads_spec::state_query_preserves_target_errors_and_busy_precedence`. All 4 tests of `api::state_query_reads_spec` pass when they run alone with 2 threads. The change does not touch the state query path.

## Review changes, 2026-12-21

The review of the pull request found 3 problems. This section records the changes and the checks that ran after them.

- The check ran before the duplicate checks and the eviction check. A deploy that the node already knew got HTTP 400 `rholang_bad_term` in place of HTTP 409 `duplicate_deploy`. The check now runs after them.
- When the parsing cost equals the shard maximum phlo limit, the advice asked for a limit above the maximum. The text for this case is now separate.
- The gate rule of the claim counted each refusal of an affordable term. It now counts only a refusal for the parsing cost. The formal statement now separates the deploys that the node already knows.

One mutant restored both earlier behaviors: the check before the duplicate checks, and no separate text for equality. The 2 new tests and `a_deploy_that_cannot_pay_for_parsing_its_term_is_refused_at_admission` fail on it.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy -p casper --all-targets -- -D warnings` | Clean |
| `cargo test -p casper --lib` | 1058 passed, 1 ignored |
| `cargo test -p node --lib` | 518 passed |
| `cargo test -p casper --test mod` filtered to `batch1::multi_parent_casper_deploy_spec`, `multi_node::mempool_eviction`, and the tests of `multi_node::v6_order_then_execute` whose names start with `a_` | 33 passed |

The full `cargo test -p casper --test mod` run was not repeated after these changes.

## Evidence tier

Binding tier only: unit tests, a protocol 7 regression test, and mutation checks. No TLA+ model, Rocq theorem, or Kani harness covers the claim. The tests sample the term lengths and do not cover the whole domain.
