---
task: rev-amount-review
branch: issue-1355
base_commit: 603a97cd2
claim: CLAIM-REV-AMOUNT-256-001
handoff_status: pending-maintainer-acceptance
next_steps:
  - The maintainer reviews the three changes and the two updated records, and accepts or rejects each record in PR #1379.
  - After acceptance, record the acceptance in each record and set its status to discharged.
---

# Rev amounts up to 2^256 - 1: review of 2026-12-21

The review of PR #1379 at commit `603a97cd2` reported three findings. This work log records the changes and the evidence.

## Finding 1: replay of blocks recorded under the old argument rules

The native processes accepted a `BigInt` argument on every shard. The code before the PR refused it with "Amount must be positive value". A block that code recorded with a `1n` argument did not replay: `ReplayCostMismatch { initial_cost: 561, replay_cost: 528 }`.

- The new module `rholang/src/rust/interpreter/accounting/rev_stack/rules.rs` reads the amount rules of the shard from one genesis datum. Without the datum, the old argument rules and the old supply limit apply.
- `rev_amounts_generator` in `standard_deploys.rs` writes the datum as the first native genesis deploy. A genesis from before this change does not contain this deploy.
- `docs/rev-stacks/decisions/issue-1355.md` records the boundary as decision 9.

The fixture `casper/tests/fixtures/v6/legacy_amounts` was written on commit `fbf833ecf`, the parent of the PR. Its genesis is the file of the existing `cross_host` fixture. To write it again, copy the test `write_legacy_amount_fixture` to that commit and run it there.

## Finding 2: sums above u64::MAX in the settlement

- `Settlement` holds the debits, the credits, the released commitments, and the owed and drawn surface amounts as `RevAmount`. The amounts of one envelope stay `u64`.
- The record encodes a sum above `u64::MAX` in new fields. A smaller sum keeps its old encoding, and the decoder refuses a second encoding of a value.
- `MembraneMeter` prices the phlo of a firing exactly. Before this change, the price stopped at `u64::MAX`, so a firing could reserve less than its charge.
- Decision 5 records the change and the reason to widen instead of refusing at admission.

## Finding 3: restart

LMDB environments stay open until a process exits. So a test in one process cannot close and open a store again. The new test starts a first process that writes the store and exits. The test process then opens the store for the first time, reads the exact amounts, and replays the block.

## Mutation checks

| Mutant | Result |
| --- | --- |
| The rules accept a `BigInt` without the genesis datum. | Detected by `a_block_recorded_before_the_wide_amounts_keeps_its_results_and_its_root`. |
| A settlement sum above `u64::MAX` is refused. | Detected by five tests, including `two_commitments_that_pass_u64_together_settle_and_release_the_rest`. |
| Genesis does not install the amount rules. | Detected by seven tests, including `a_v6_genesis_at_18_decimals_holds_wallets_and_bonds_past_the_signed_64_bit_bound`. |

## Commands and results

The source is commit `603a97cd2` plus the change. The builds used the debug profile.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Clean |
| `cargo clippy --workspace --all-targets -- -D warnings` | Clean |
| All test binaries of `casper`, `rholang`, and `node`, in parallel parts | 5808 passed, 55 failed, 102 ignored |
| The 38 failed tests of `casper/tests/mod.rs`, again, in 8 parts with 2 threads each | 37 passed, 1 failed |
| The branch merged with `ca-canary` at `59257ee1a`: 35 focused tests, which include the replay of the legacy fixture | 35 passed |

The 55 failures of the parallel run:

- 37 tests of `casper/tests/mod.rs` pass in the second run. The first run had a load average above 400. Most of these tests stopped at their own time limits.
- `multi_node::v6_order_then_execute::validators_agree_on_racing_blocks_without_merging_or_replaying_on_the_consensus_path` fails in both runs with "the executors did not fix canonical records". It fails with the same message on `fbf833ecf`, the parent of the PR.
- 17 tests of `node/tests/soak_observer.rs` refuse the debug test binary because it is larger than their 512 MB limit. The same 17 tests fail on `fbf833ecf`. With a stripped binary, all 23 tests pass.

## Ledger changes

The tooling is the pinned CbC runtime of this branch, revision `2cfd9faff91e021e1ac3c754278c3ead15973468`.

- The claim document `docs/claims/rev-amount-uint256.md` adds the amount rules to the genesis part, the formal statement, the evidence, and the gate rule.
- `standard_deploys.rs`: the record for `CLAIM-REV-AMOUNT-256-001` is written again for the changed source and claim document. The status stays `pending`.
- `reduce.rs`: the source does not change. The record is written again only to bind the changed claim document. The status stays `pending`.
