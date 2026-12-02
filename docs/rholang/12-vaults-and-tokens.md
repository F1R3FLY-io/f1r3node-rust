# Vaults and Tokens

The vault system manages persistent REV custody. `MakeMint` supplies the purse
machinery, while the registered `SystemVault` provides authenticated transfers,
protocol minting, cost reservation, exact burn, proposer-fee transfer, and
refund. Wallets and their vault purses are reusable and refillable; creating a
new key is not required for each transfer or process execution.

**Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1).** The merge drops the settlement contracts `applyCost` and `applyPhloCost` of the branch from `SystemVault.rho`. So `SystemVault` no longer reserves cost, burns, pays a proposer fee or refunds. On protocol 6, `SystemVault` is not the custodian, and the settlement burns nothing (DR-139 item 3). The `protocolMint` contract left `SystemVault.rho` before the merge, in merge `1d325b996` (2026-10-01). Its first parent `f9bd3895d` still has it. Restore: `git show 14b867d52:casper/src/main/resources/SystemVault.rho | sed -n '278,474p'` and `git show f9bd3895d:casper/src/main/resources/SystemVault.rho | sed -n '399,430p'`.

**Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13).** The authenticated transfers above belong to `SystemVault.rho` of the protocol-1 genesis (dev's protocol). A protocol-6 genesis deploys `SystemVaultV6.rho` with the same key, and a node of this merge refuses every other genesis (`casper/src/rust/genesis/genesis.rs` and `casper/src/rust/casper.rs`). That facade reads balances through `rho:rev:wallet`, and it refuses a vault `transfer` and the authorization keys. On protocol 6, a deployment moves REV with `rho:rev:wallet` at the top level of the deployment. Restore the replaced genesis line: line 157 of `git show 14b867d52:casper/src/rust/genesis/genesis.rs`.

See [Cost-accounted Rholang](13-cost-model.md) for the integrated compute and
storage cost model and [Wallet-funded process lifecycle](20-wallet-funded-processes.md)
for the end-to-end wallet, purse, process, cryptography, and consensus flow.

## Architecture

**Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13).** The block below shows the API of `SystemVault.rho` of the protocol-1 genesis (dev's protocol). On protocol 6, `SystemVaultV6.rho` answers `find`, `balance` and `findOrCreate`, and it refuses `deployerAuthKey` and `unforgeableAuthKey`. A vault of that facade answers `balance` and refuses `transfer`. The tests `the_facade_refuses_a_transfer_and_moves_nothing`, `the_facade_finds_or_creates_a_vault_that_reads_its_balance` and `the_facade_refuses_the_authorization_keys` (`casper/tests/util/rholang/system_vault_v6_test.rs`) check this API. Restore the replaced genesis line: line 157 of `git show 14b867d52:casper/src/rust/genesis/genesis.rs`.

```
SystemVault (rho:vault:system)
  |-- findOrCreate(address) -> vault instance
  |-- deployerAuthKey(deployerId) -> auth key
  |
  +-- vault instance
        |-- transfer(to, amount, authKey, ack)
        |-- balance(ret)
```

## Vault Addresses

Vault addresses are derived from public keys using `rho:vault:address`.

### Get Address from Public Key

```rho
new vaultAddr(`rho:vault:address`) in {
  new ret in {
    vaultAddr!("fromPublicKey", publicKeyBytes, *ret) |
    for (@address <- ret) {
      stdout!(address)
    }
  }
}
```

### Get Address from Deployer ID

```rho
new vaultAddr(`rho:vault:address`),
    deployerId(`rho:system:deployerId`) in {
  new ret in {
    vaultAddr!("fromDeployerId", *deployerId, *ret) |
    for (@address <- ret) {
      stdout!(address)
    }
  }
}
```

## SystemVault

The SystemVault contract is registered in the registry at `rho:vault:system`.

### Looking Up the SystemVault

```rho
new lookup(`rho:registry:lookup`), sysCh in {
  lookup!(`rho:vault:system`, *sysCh) |
  for (@(_, SystemVault) <- sysCh) {
    // SystemVault is now available
  }
}
```

### Finding or Creating a Vault

```rho
@SystemVault!("findOrCreate", address, *vaultCh) |
for (@(success, vault) <- vaultCh) {
  if (success) {
    // vault is the vault instance channel
  }
}
```

Returns `(true, vault)` on success or `(false, errorMessage)` on failure.

### Checking Balance

```rho
new lookup(`rho:registry:lookup`), sysCh, stdout(`rho:io:stdout`) in {
  lookup!(`rho:vault:system`, *sysCh) |
  for (@(_, SystemVault) <- sysCh) {
    new vaultCh in {
      @SystemVault!("findOrCreate", myAddress, *vaultCh) |
      for (@(true, vault) <- vaultCh) {
        new balCh in {
          @vault!("balance", *balCh) |
          for (@balance <- balCh) {
            stdout!(["Balance:", balance])
          }
        }
      }
    }
  }
}
```

### Transferring Funds

**Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13).** This section describes `SystemVault.rho` of the protocol-1 genesis (dev's protocol). A protocol-6 genesis deploys `SystemVaultV6.rho` with the same key, and a node of this merge refuses every other genesis (`casper/src/rust/genesis/genesis.rs` and `casper/src/rust/casper.rs`). The vault of that facade refuses `transfer` and moves no REV (`the_facade_refuses_a_transfer_and_moves_nothing` in `casper/tests/util/rholang/system_vault_v6_test.rs`). On protocol 6, a deployment moves REV with `rho:rev:wallet` at the top level of the deployment. Restore the replaced genesis line: line 157 of `git show 14b867d52:casper/src/rust/genesis/genesis.rs`.

Transfers require an authentication key derived from the deployer's identity.

```rho
new lookup(`rho:registry:lookup`), sysCh,
    deployerId(`rho:system:deployerId`),
    stdout(`rho:io:stdout`) in {

  lookup!(`rho:vault:system`, *sysCh) |
  for (@(_, SystemVault) <- sysCh) {

    new vaultCh, targetCh, keyCh in {
      @SystemVault!("findOrCreate", fromAddress, *vaultCh) |
      @SystemVault!("findOrCreate", toAddress, *targetCh) |
      @SystemVault!("deployerAuthKey", *deployerId, *keyCh) |

      for (@(true, vault) <- vaultCh;
           key <- keyCh;
           @(true, _) <- targetCh) {

        new resultCh in {
          @vault!("transfer", toAddress, 100, *key, *resultCh) |
          for (@result <- resultCh) {
            stdout!(["Transfer result:", result])
          }
        }
      }
    }
  }
}
```

An incoming transfer can refill the same vault any number of times. It moves
existing REV from the authenticated source purse to the destination purse and
does not mint, replace, or consume the destination wallet. If a cost-accounted
process is already running, the credit does not enlarge that process's fixed
certificate; it is available to a later admission whose pre-state includes the
transfer.

## Cost-accounting settlement

**Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1).** This section describes the settlement of the branch before the merge. The merge drops `applyCost` and `applyPhloCost` from `SystemVault.rho`, and it deletes `supply.rs`, which applied the located-stack pops. On protocol 6, `settle_block` in `casper/src/rust/v6/settle.rs` pays the COMM phlo to the proposer and the stored-byte phlo to the compute wallet (DR-139 item 3). The tests `comms_are_paid_to_the_proposer_in_the_canonical_form`, `compute_is_paid_to_the_compute_wallet_and_the_charge_never_passes_delta` and `settlement_releases_unspent_commitments_and_conserves_the_supply` in `casper/tests/v6/settlement_spec.rs` check this settlement. Restore: `git show 14b867d52:casper/src/main/resources/SystemVault.rho | sed -n '278,474p'` and `git show 14b867d52:casper/src/rust/util/rholang/costacc/supply.rs | sed -n '154,266p'`.

The internal `SystemVault.applyCost` operation is restricted to authenticated
system execution. It receives the certificate reservation identity,
component-wise maximum allocations, exact realized charges, proposer address,
and system authority token. Within one lexical transaction it:

1. reserves the certified maximum from every source purse;
2. validates that exact compute and byte charges stay within that maximum;
3. burns exact execution cost;
4. transfers the deterministic fee to the proposer; and
5. returns unused capacity before completing.

No user contract can call this path with ambient authority. The enclosing node
checkpoint commits vault changes, located-stack pops, RSpace state, and cost
evidence together. Failure restores the pre-state.

## Vault Registration

**Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13).** The `_deposit` receiver and `_transferTemplate` of this section belong to `SystemVault.rho` of the protocol-1 genesis (dev's protocol). On protocol 6, `findOrCreate` of `SystemVaultV6.rho` asks `rho:rev:wallet` for the wallet of the address. For each call that finds the wallet, it returns a new vault bundle, and the facade registers no `_deposit` receiver and no `_transferTemplate`. The test `the_facade_finds_or_creates_a_vault_that_reads_its_balance` (`casper/tests/util/rholang/system_vault_v6_test.rs`) checks that the vault of a funded key reads 250 and the vault of a new key reads 0. Restore the replaced genesis line: line 157 of `git show 14b867d52:casper/src/rust/genesis/genesis.rs`.

`SystemVault.findOrCreate(address)` does two things:

1. Computes the per-address vault instance channel.
2. Registers the per-vault contracts (including the internal `_deposit` receiver) in the tuplespace.

`_transferTemplate` calls `findOrCreate` on the destination before it sends `_deposit`, so every transfer registers its destination and moves the source balance inside the sender's own deploy. The source funds are not held in an intermediate purse and are not debited by a later deploy that another key signed.

`findOrCreate` is atomic per vault address: a `vaultMapLock` token held across the `TreeHashMap.get` and (when creation is needed) the `_create` + `set` makes concurrent callers for the same address agree on one vault instance and share its `_deposit` listener. Two parallel transfers to the same fresh address in one deploy therefore both land in the same purse.

Calling `findOrCreate` on the destination is not required for a transfer to complete. It remains a reasonable idiom when the deploy also wants to observe the destination vault directly — for example, to read the target balance in the same deploy.

## Mergeable-Tagged Channels

**Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1, DR-139 item 1).** A protocol-6 block does not merge parent states: it carries no merge results, and its merge base is its main parent (`check_structure` in `casper/src/rust/v6/validity.rs`). The interim protocol-6 merge rule of the branch (`v6_merge`, DR-120) retires, so the merge across blocks in this section is protocol-1 behavior (dev's protocol). On protocol 6, the executor uses the rules of mergeable channels when it merges the runs of one block (`merge_runs` in `casper/src/rust/v6/merge.rs`). The test `mergeable_channels_merge_only` (`casper/src/rust/v6/footprint.rs`) checks that two runs that write the same mergeable channel do not conflict. Restore the retired merge rule: `git show 14b867d52:casper/src/rust/util/rholang/costacc/v6_merge/mod.rs`.

Some channels in F1R3FLY are tagged so that concurrent writes from sibling blocks merge instead of conflicting. Vault balances are one example (`IntegerAdd` — the deltas sum across chains); the registry's `TreeHashMap` interior-node bitmaps are another (`BitmaskOr` — the bitmaps are OR-merged). Channels of shape `@(*tag, ...)` where `tag` is bound to a known URI (`rho:system:bitmaskMergeableTag` for `BitmaskOr`) are detected by the merger at evaluation time.

A contract author can opt into mergeable semantics by binding the same URI:

```rho
new bitmaskTag(`rho:system:bitmaskMergeableTag`) in {
  // sends/consumes on @(*bitmaskTag, ..., ...) get BitmaskOr semantics
}
```

Mergeable channels rely on a contract-maintained invariant: at any observation point the channel holds zero or one Datum. Registry.rho upholds this with the lock pattern

```rho
for (@val <- @(*bitmaskTag, node, *storeToken)) {
  // compute newVal from val
  @(*bitmaskTag, node, *storeToken)!(newVal)
}
```

The linear consume `<-` removes the existing Datum; the contract publishes a fresh one. Always exactly one Datum.

Two situations silently break this invariant and corrupt the contract's own state. Neither breaks consensus or determinism, but a contract that hits either of them will diverge from its intended behavior on the very first lock cycle.

### Don't use `!!` (replicated send) on a mergeable-tagged channel

```rho
// WRONG — !! makes the Datum persistent, so the lock-acquire `<-` doesn't remove it
@(*bitmaskTag, node, *storeToken)!!(initVal) |
for (@val <- @(*bitmaskTag, node, *storeToken)) {
  @(*bitmaskTag, node, *storeToken)!(newVal)  // adds a SECOND Datum
}
```

The persistent Datum survives the consume, so the contract's release `!` adds a second Datum alongside the persistent one. Each lock cycle adds another. The merger's numeric multi-value reader OR-folds (or for `IntegerAdd` picks max of) every Datum on the channel on every read — so reads return a value that's the OR (or max) of every value the channel ever held, not the most recent write. Use `!` (linear send), not `!!`.

### Don't read with `<<-` and write with `!` without an intervening linear consume

```rho
// WRONG — <<- peeks without consuming; two concurrent peeks see the same val
for (@val <<- @(*bitmaskTag, node, *storeToken)) {
  @(*bitmaskTag, node, *storeToken)!(newVal)  // both branches publish
}
```

`<<-` reads without consuming, so two parallel readers can both observe the pre-state and both publish. The channel ends up with multiple Datums. Use `<<-` for read-only paths and the linear-consume `<-` form for read-modify-write.

The runtime can't tell an intended-singleton mergeable channel from an intended-multiset one — the persistence flag and `<<-` vs `<-` are valid Rholang in general. If you build on top of a mergeable-tagged channel, model the lifetime explicitly and prefer the Registry.rho lock pattern for any update step.

## MakeMint

MakeMint is a token factory that creates purses with controlled minting.

### Creating a Mint

```rho
// MakeMint is available via registry
new lookup(`rho:registry:lookup`), mintCh in {
  lookup!(`rho:id:makemint_uri`, *mintCh) |
  for (makeMint <- mintCh) {
    new purseCh in {
      makeMint!(*purseCh) |
      for (mint <- purseCh) {
        // mint is a new currency mint
      }
    }
  }
}
```

### Purse Operations

A purse holds a balance in a specific currency.

```rho
// Create a purse with initial balance
@mint!("makePurse", 1000, *purseCh) |
for (purse <- purseCh) {

  // Check balance
  new bal in {
    @purse!("getBalance", *bal) |
    for (@balance <- bal) {
      stdout!(balance)   // 1000
    }
  } |

  // Split: create new purse with some funds
  new splitCh in {
    @purse!("split", 300, *splitCh) |
    for (@result <- splitCh) {
      // result contains the new purse with 300
      // original purse now has 700
    }
  } |

  // Deposit: move funds from one purse to another
  new ack in {
    @targetPurse!("deposit", 200, *sourcePurse, *ack) |
    for (@result <- ack) {
      // funds moved
    }
  }
}
```

Key properties:
- Purses can only hold one currency (cross-currency deposits fail)
- Balances cannot go negative (NonNegativeNumber enforcement)
- Overflow protection on deposits

## AuthKey

**Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13).** This section describes the protocol-1 genesis (dev's protocol). On protocol 6, `SystemVaultV6.rho` refuses `deployerAuthKey` and `unforgeableAuthKey` with a message (`the_facade_refuses_the_authorization_keys` in `casper/tests/util/rholang/system_vault_v6_test.rs`). A node of this merge refuses every genesis other than protocol 6, so `SystemVault` gives no authorization key on it. Restore the replaced genesis line: line 157 of `git show 14b867d52:casper/src/rust/genesis/genesis.rs`.

Authentication keys provide deployer-identity-based authorization.

```rho
// Get an auth key from the deployer's identity
new deployerId(`rho:system:deployerId`) in {
  @SystemVault!("deployerAuthKey", *deployerId, *keyCh) |
  for (key <- keyCh) {
    // key authorizes operations for this deployer
  }
}
```

Auth keys are used for vault transfers and other privileged operations. They cannot be forged because they depend on unforgeable deployer identity channels.

## NonNegativeNumber

A wrapper ensuring a number never goes below zero. Used internally by MakeMint.

```rho
// Create
@NonNegativeNumber!(100, *nnCh) |
for (nn <- nnCh) {

  // Add
  new ret in {
    @nn!("add", 50, *ret) |
    for (@success <- ret) { ... }   // true, value is now 150
  } |

  // Subtract
  new ret in {
    @nn!("sub", 200, *ret) |
    for (@success <- ret) { ... }   // false, would go negative
  }
}
```

## MultiSigSystemVault

**Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13 and [P2-11](../rev-stacks/decisions/P2-11.md) decision 6).** A protocol-6 genesis does not deploy `MultiSigSystemVault` (`casper/src/rust/genesis/genesis.rs`). On protocol 1 it holds the slashed funds of PoS. On protocol 6 a slash moves the bond to the compute wallet. A node of this merge refuses every genesis other than protocol 6, so this section describes the protocol-1 genesis (dev's protocol) only. Restore the replaced genesis lines: lines 158 and 194 of `git show 14b867d52:casper/src/rust/genesis/genesis.rs`.

A variant of SystemVault requiring multiple signature approvals for transfers. Used for governance-controlled funds.

```rho
// Requires N-of-M signatures to authorize
@MultiSigVault!("transfer", toAddress, amount, signatures, *resultCh) |
for (@result <- resultCh) {
  // result indicates success/failure
}
```

See `casper/src/main/resources/MultiSigSystemVault.rho` and `casper/src/test/resources/MultiSigSystemVaultTest.rho` for the full implementation and tests. **Retired by the ca-canary merge of 2026-11-30 (the user's ruling of 2026-11-30, removals item 2).** The merge deletes `MultiSigSystemVaultTest.rho` and its driver, because the suite needs a genesis older than protocol 6, which the merged node refuses (DR-134). Restore the two files with `git show 14b867d52:casper/tests/genesis/contracts/multi_sig_system_vault_spec.rs` and `git show 14b867d52:casper/src/test/resources/MultiSigSystemVaultTest.rho`, and uncomment the module line `multi_sig_system_vault_spec` in `casper/tests/genesis/contracts/mod.rs`.
