# Issue 1419 decisions: one cell for the credits of a wallet

Issue [#1419](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1419). Branch `issue-1419`, cut from `issue-1355` (e61977b43).

Settlement paid the proposer and the compute wallet with a new cell for each paid block. Only a debit combined the cells of a wallet, and these two wallets are rarely debited. The history writes all cells of a channel as one leaf, and each block wrote that leaf again. After `n` paid blocks, the cold store held `n` copies of a leaf that grew by one cell each time. The store grew with the square of the number of blocks.

A probe of 60 paid blocks measured 60 cells and a leaf of 25 KB for each of the two wallets. With one cell, the leaf is 426 bytes.

| # | Decision | Alternatives | Reason | Reversible |
|---|----------|--------------|--------|------------|
| 1 | A deposit adds the amount to the cell of the wallet. The wallet holds one cell after each credit. The rule applies to each credit: fees, transfers, bond releases, mints, and genesis allocations. It replaces "deposits as separate datums" in decision 5 of [P2-21](P2-21.md). | Combine only the two fee wallets at the end of settlement. | One rule in `RevStacks::deposit` covers every caller, and every wallet keeps the same form. | Yes |
| 2 | A new genesis runs `rho:rev:genesis` with the command `credits` and the value `"combined"` before the first mint. The command writes one datum on the channel hashed from `f1r3fly/rev-stack/credit-rules/v1`. Without the datum, a deposit adds a separate cell as before. The command is refused a second time, after a mint, and for another value. | Reuse the amount rules datum of [issue 1355](issue-1355.md). A new protocol version. A block height in the configuration. | A combined cell changes the state root. A shard keeps the rules of its genesis, so its recorded blocks replay to the same roots. A separate datum keeps a shard that has only the amount rules on its recorded roots. | Before a shard launches with the datum |

Runs do not write wallets. The journal of P2-21 carries the moves to settlement, which applies them in one order. So a combined cell adds no conflict to the merge.

## Compatibility boundary

- A shard whose genesis has no datum keeps separate cells, also after an upgrade of its nodes. Its store continues to grow. There is no migration of a running shard.
- A new protocol 7 genesis has a different root, because it holds the credit rules datum.

## Tests

- `rholang/tests/rev_genesis_spec.rs`: the credit rules install once and only before the first mint. Three deposits give three cells without the rules and one cell with them, with the same balance.
- `casper/tests/v6/gated_executor_spec.rs`: over five paid blocks with a transfer each, the payer, the receiver, the proposer, and the compute wallet hold one cell each. Each block replays to the same root, and the balances are the sums of the credits.
- `casper/tests/genesis/v6_genesis_wallets_spec.rs`: genesis installs the credit rules before the wallets.
- `casper/tests/v6/exit_spec.rs`: a block recorded before the amount rules replays to its recorded root, with separate cells.
