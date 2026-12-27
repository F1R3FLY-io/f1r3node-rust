---
task: rev-amount-cbc-evidence
branch: issue-1355
base_commit: e5b7a5ddf
claim: CLAIM-REV-AMOUNT-256-001
handoff_status: pending-maintainer-acceptance
next_steps:
  - The maintainer reviews the two records and the reduce.rs ledger change, and accepts or rejects each record in PR #1379.
  - After acceptance, record the acceptance in each record and set its status to discharged.
---

# Rev amounts up to 2^256 - 1: CbC evidence

## Scope

Pull request #1379 (issue #1355) changes two files that carry `cbc=mandatory`:

- `casper/src/rust/genesis/contracts/standard_deploys.rs`
- `rholang/src/rust/interpreter/reduce.rs`

Each file gets a named record for `CLAIM-REV-AMOUNT-256-001` in [the claim document](../claims/rev-amount-uint256.md). The records stay `pending` until the maintainer accepts them in the pull request.

## Tier reached

| Tier | Result |
| --- | --- |
| Refutation | Not reached. No TLA+ model covers the amounts. |
| Construction | Pending. No Rocq theorem or Kani harness covers the amounts. Kani is not installed on the build host. |
| Binding | Property tests, boundary tests, regression tests, and mutation checks. |

## Binding evidence

New tests in `rholang/src/rust/interpreter/accounting/rev_stack/tests.rs`:

- `every_boundary_amount_literal_compiles_to_the_same_canonical_amount`: 0, 2^256 - 1, and 2^k - 1, 2^k, 2^k + 1 for k in 1, 32, 63, 64, 127, 128, 160, 192, 255. For each amount, `Compiler::source_to_adt(amount_literal(a))` must equal `amount_par(a)`, and `amount_arg` and `stored_amount` must give `a`.
- `an_amount_literal_compiles_to_the_same_canonical_amount`: the same check as a property test over random 256-bit, random 64-bit, and boundary amounts.
- `checked_sum_is_the_exact_sum_or_refuses_an_overflow`: lists of up to five amounts, compared with `BigUint` addition.
- `saturating_add_is_the_exact_sum_capped_at_the_largest_amount`: pairs of amounts, compared with `BigUint` addition.

Existing tests of the pull request:

- `casper/tests/genesis/v6_genesis_wallets_spec.rs`: the genesis generators of `standard_deploys.rs` write wallets and bonds above `i64::MAX` at 18 decimals, and genesis refuses a supply above 2^256 - 1.
- `rholang/tests/rev_genesis_spec.rs`: genesis reaches a supply of exactly 2^256 - 1, refuses an overflowing supply before it writes, and refuses negative and too wide amounts.
- `rholang/tests/signed_region_spec.rs`: stack payments through `reduce.rs` move one unit for each stack cell, and a stack that the writer cannot pay moves nothing.

## Mutation checks

| Mutant | Result |
| --- | --- |
| `amount_literal` writes an amount above `i64::MAX` without the `n` suffix. | Detected by both literal tests. |
| `stack_payees` in `reduce.rs` adds two units for a repeated signature. | Detected by two `signed_region_spec` tests. |

The source was restored after each mutant.

## Commands and results

The source is commit `e5b7a5ddf` plus the new tests. The build used a separate target directory, release profile, and `CARGO_BUILD_JOBS=64`.

| Command | Result |
| --- | --- |
| `cargo test --release --lib accounting::rev_stack` (in `rholang`) | 50 passed |
| `cargo test --release --test signed_region_spec --test rev_genesis_spec --test rev_wallet_spec --test rev_reserve_spec --test funders_spec` (in `rholang`) | 13, 14, 11, 4, and 2 passed |
| `cargo test --release --test mod genesis::v6_genesis_wallets_spec` (in `casper`) | 5 passed |

## Ledger changes

The tooling is the pinned CbC runtime of this branch, revision `2cfd9faff91e021e1ac3c754278c3ead15973468`.

### reduce.rs

The ledger `docs/cbc-evidence/rholang-src-rust-interpreter-reduce-rs.md` held one legacy waiver without a claim identifier. The maintainer recorded it for the seal-interning changes of PR #1322 and PR #1327. The tooling cannot add a named claim to such a ledger. The migration follows the method of commit `72f404519`:

- Add `schema` = `cbc-claim/v1` and `claim_id` = `PR1322-SEAL-INTERNING` to the waiver. The status, claim, evidence, and waiver reason do not change.
- Declare the claim set with `PR1322-SEAL-INTERNING` and `CLAIM-REV-AMOUNT-256-001`.
- Record the new claim as a second named record.

Git keeps the original bytes of the ledger at commit `e5b7a5ddf`.

### standard_deploys.rs

The file had no ledger. The new ledger `docs/cbc-evidence/casper-src-rust-genesis-contracts-standard-deploys-rs.md` holds one named record for `CLAIM-REV-AMOUNT-256-001`.
