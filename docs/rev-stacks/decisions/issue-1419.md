# Issue 1419 decisions: one cell for the credits of a wallet

Issue [#1419](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1419). Branch `issue-1419`, cut from `issue-1355` (e61977b43).

Settlement paid the proposer and the compute wallet with a new cell for each paid block. Only a debit combined the cells of a wallet, and these two wallets are rarely debited. The history writes all cells of a channel as one leaf, and each block wrote that leaf again. After `n` paid blocks, the cold store held `n` copies of a leaf that grew by one cell each time. The store grew with the square of the number of blocks.

A probe of 60 paid blocks measured 60 cells and a leaf of 25 KB for each of the two wallets. With one cell, the leaf is 426 bytes.

| # | Decision | Alternatives | Reason | Reversible |
|---|----------|--------------|--------|------------|
| 1 | A deposit adds the amount to the cell of the wallet. The wallet holds one cell after each credit. The rule applies to each credit: fees, transfers, bond releases, mints, and genesis allocations. It replaces "deposits as separate datums" in decision 5 of [P2-21](P2-21.md). | Combine only the two fee wallets at the end of settlement. | One rule in `RevStacks::deposit` covers every caller, and every wallet keeps the same form. | Yes |
| 2 | A new genesis runs `rho:rev:genesis` with the command `credits` and the value `"combined"` before the first mint. The command writes one datum on the channel hashed from `f1r3fly/rev-stack/credit-rules/v1`. Without the datum, a deposit adds a separate cell as before. The command is refused a second time, after a mint, and for another value. | Reuse the amount rules datum of [issue 1355](issue-1355.md). A new protocol version. A block height in the configuration. | A combined cell changes the state root. A shard keeps the rules of its genesis, so its recorded blocks replay to the same roots. A separate datum keeps a shard that has only the amount rules on its recorded roots. | Before a shard launches with the datum |
| 3 | A read of a rules datum fails with a state-read error when the trie refers to a cold-store leaf that the store does not hold. Only a channel without a trie entry reads as absent. `CreditRules::at`, `AmountRules::at`, and the other wallet datums use this checked read in each configuration. A transfer reads the credit rules before it debits the payer. | Read the rules through the configured reader, which returns no data for a missing leaf unless `enable-strict-missing-leaf` is set. | A missing leaf otherwise selects separate cells on a shard with combined credits. The node then writes a root that its peers do not write, although the balances agree. See #1225 and #1428. | Yes |
| 4 | The native genesis deploys get consecutive timestamps in their order: the amount rules, the credit rules, each wallet batch, the hooks, and the bonds. | Keep the shared timestamp and change the signer of the credit rules deploy. | These deploys have the same signer and no valid-after block. A shared timestamp gives the same name seed, so the deploys create the same names. | Before a shard launches |

Runs do not write wallets. The journal of P2-21 carries the moves to settlement, which applies them in one order. So a combined cell adds no conflict to the merge.

## Compatibility boundary

- A shard whose genesis has no datum keeps separate cells, also after an upgrade of its nodes. Its store continues to grow. There is no migration of a running shard.
- A new protocol 7 genesis has a different root, because it holds the credit rules datum and its native deploys have new timestamps.

## Tests

- `rholang/tests/rev_genesis_spec.rs`: the credit rules install once and only before the first mint. Three deposits give three cells without the rules and one cell with them, with the same balance.
- `casper/tests/v6/gated_executor_spec.rs`: over five paid blocks with a transfer each, the payer, the receiver, the proposer, and the compute wallet hold one cell each. Each block replays to the same root, and the balances are the sums of the credits.
- `casper/tests/genesis/v6_genesis_wallets_spec.rs`: genesis installs the credit rules before the wallets.
- `casper/tests/v6/exit_spec.rs`: a block recorded before the amount rules replays to its recorded root, with separate cells.
- `rspace++/src/rspace/history/instances/rspace_history_reader_impl.rs`: a checked read of a channel with a missing cold-store leaf fails, also when the reader is permissive. A channel without a trie entry reads as empty. The hot store gives the same results.
- `rholang/src/rust/interpreter/accounting/rev_stack/tests.rs`: when the credit rules leaf is lost, a credit and a transfer fail with a store error, and no wallet changes. On a real store, a credit to a funded wallet fails in play and in replay after the rules leaf is deleted. Without the rules datum, the credit adds a separate cell. With the datum and its leaf, the credit combines the cells.
- `casper/tests/genesis/v6_genesis_wallets_spec.rs`: with three wallet batches, each genesis deploy has its own name seed.
- `rholang/tests/rev_genesis_spec.rs`: when the leaf of a wallet is missing, a `balance` call through `rho:rev:wallet` fails with a store error, and the contract gets no reply. After the leaf returns, the same call answers with the balance.
- `rholang/src/rust/interpreter/accounting/rev_stack/tests.rs`: a permissive read caches an empty wallet while its leaf is missing. After the leaf returns in the same hot store, the balance is 10, and a credit of 5 gives 15.
