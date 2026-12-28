---
task: rev-amount-pos-bigint
branch: issue-1355
base_commit: 8f65d0212
claim: CLAIM-REV-AMOUNT-256-001
handoff_status: pending-maintainer-acceptance
next_steps:
  - The maintainer reviews the PoS contract change and the two updated records, and accepts or rejects each record in PR #1379.
  - After acceptance, record the acceptance in each record and set its status to discharged.
---

# Rev amounts up to 2^256 - 1: PoS bonds as BigInt

## Problem

The protocol 7 PoS contract (`casper/src/main/resources/PoSV6.rhox`) held each bond as an `Int`. Rholang arithmetic does not mix `Int` and `BigInt`. With amounts up to 2^256 - 1, this caused two defects:

- A native bond above `i64::MAX` (9.22 tokens at 18 decimals) made the block close stop with a type error in the pending-bond settlement.
- Genesis wrote the initial PoS bonds as `Int` literals, so a genesis stake above `i64::MAX` did not reach the contract.

## Change

- `PoSV6.rhox` holds every bond as a `BigInt`. `"bond"` accepts an `Int` or a `BigInt` and stores the `BigInt`. The pending-bond settlement converts the native bond balance with `toBigInt()` before it compares and subtracts. The zero values of the bond maps, the release sums, and the slash are `0n`.
- `pos_v6_generator` in `casper/src/rust/genesis/contracts/standard_deploys.rs` writes the initial bonds with `ProofOfStake::initial_bonds`, which adds the `n` suffix to each stake.
- `docs/rev-stacks/decisions/issue-1355.md` records the change as decision 8.

A new protocol 7 genesis holds `BigInt` bonds, so its state root is different. A running shard keeps the PoS code that its genesis installed.

## Binding evidence

New tests in `casper/tests/v6/pos_bond_admin_spec.rs`:

- `a_bond_above_the_signed_64_bit_bound_settles_and_is_released_exactly`: a PoS bond of `2^65+7` settles, withdraws, and returns to the wallet exactly.
- `a_small_pos_bond_on_a_native_bond_above_the_signed_64_bit_bound_admits_and_releases_the_rest`: a PoS bond of 1000 on a native bond above `2^65` settles and releases the rest.
- `a_genesis_stake_above_the_signed_64_bit_bound_reaches_pos_and_closes_blocks`: a genesis stake of `2^65+3` reaches PoS, and the next block closes succeed.

## Mutation checks

| Mutant | Result |
| --- | --- |
| `pos_v6_generator` writes the initial bonds without the `n` suffix. | Detected: 3 tests fail, including `a_genesis_stake_above_the_signed_64_bit_bound_reaches_pos_and_closes_blocks`. |
| The pending-bond settlement compares the bond total with the `Int` native balance. | Detected: 10 tests of `pos_bond_admin_spec` fail. |

The source was restored after each mutant.

## Commands and results

The source is commit `8f65d0212` plus the change. The build used a separate target directory, the debug profile, and 32 build jobs.

| Command | Result |
| --- | --- |
| `cargo test -p casper --test mod -- v6:: genesis::v6_genesis_wallets_spec` | 156 passed, 9 ignored |
| The same command with the filters `v6::pos_bond_admin_spec genesis::v6_genesis_wallets_spec`, once for each mutant | 3 and 10 failed |

## Ledger changes

The tooling is the pinned CbC runtime of this branch, revision `2cfd9faff91e021e1ac3c754278c3ead15973468`.

- The claim document `docs/claims/rev-amount-uint256.md` adds the PoS genesis bonds to the genesis part, the new test to the evidence, and a PoS bond that differs from its genesis stake to the gate rule.
- `standard_deploys.rs`: the record for `CLAIM-REV-AMOUNT-256-001` is written again for the changed source and claim document. It references this work log. The status stays `pending`.
- `reduce.rs`: the source and the evidence do not change. The record for `CLAIM-REV-AMOUNT-256-001` is written again only to bind the changed claim document. The status stays `pending`.

Git keeps the earlier records at commit `8f65d0212`.
