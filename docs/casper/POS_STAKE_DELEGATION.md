# PoS Stake Delegation Mechanism

## Scope

This document describes the delegation extension in:

- `casper/src/main/resources/PoS.rhox`
- `casper/src/main/resources/PoSV6.rhox` (protocol 6, section [Protocol 6](#protocol-6))
- `casper/src/test/resources/PoSTest.rho`, retired by the ca-canary merge of 2026-11-25 (DR-139 item 13). Restore: `git show 3c5d4fe4cd2844e502b6847715fa15a53d6a181b:casper/src/test/resources/PoSTest.rho`

This revision includes:

- on-chain delegator reward accrual + claiming
- undelegation cooldown (`undelegate` request + `completeUndelegate` transfer)

## Goal

Allow an external account to stake to an already bonded validator without becoming a validator itself.

Delegated stake contributes to validator effective stake for reward weight and slashing exposure.

## State Model

PoS state now includes:

- `allBonds : Map[ValidatorPk, BigInt]`
  - Validator self-bond only.
- `delegations : Map[DelegatorPk, Map[ValidatorPk, BigInt]]`
  - Ownership ledger of delegated stake.
- `validatorDelegators : Map[ValidatorPk, Map[DelegatorPk, Nil]]`
  - Reverse index used to bound and localize validator delegation operations.
- `delegatedTotals : Map[ValidatorPk, BigInt]`
  - Aggregated delegated stake per validator.
- `delegatorRewards : Map[DelegatorPk, Map[ValidatorPk, BigInt]]`
  - Accrued rewards claimable by delegators, bucketed by validator internally.
  - `getDelegatorRewards` returns the flattened `Map[DelegatorPk, BigInt]` view.
- `pendingUndelegations : Map[DelegatorPk, Map[ValidatorPk, (BigInt, Int)]]`
  - Pending undelegation principal by delegator/validator as `(amount, unlockBlock)`.
  - Unlocking principal is excluded from future effective stake, but remains slashable escrow until `completeUndelegate`.

Effective stake is computed as:

- `effectiveBonds[validator] = allBonds[validator] + delegatedTotals.getOrElse(validator, 0n)`

Slashing deletes the validator from `allBonds`, so slashed validators do not leave permanent zero-bond entries. `computeEffectiveBonds` also ignores stale `delegatedTotals` entries for validators missing from positive `allBonds`.

## Public Contract API

Stake amounts, vault balances, and accrued rewards use `BigInt` in native base units.
The `bond`, `delegate`, and `undelegate` methods require BigInt amounts, such as `40n`, and reject `Int` amounts.
The validator and delegation REST endpoints return monetary values as decimal strings.
Block heights, including `unlockBlock`, remain JSON numbers.
Clients must preserve monetary precision and must not convert these strings to JavaScript `number` values.

This proposal changes execution, consensus encoding, and metadata storage without changing the protocol version.
Existing or mixed-version networks require a coordinated activation and state migration before deployment.

### Existing method with changed semantics

- `PoS("getBonds", returnCh)`
  - Returns **raw self-bonds** (`allBonds`), matching legacy semantics.

### New read methods

- `PoS("getEffectiveBonds", returnCh)`
- `PoS("getDelegations", returnCh)`
- `PoS("getDelegatedTotals", returnCh)`
- `PoS("getDelegatorRewards", returnCh)`
- `PoS("getPendingUndelegations", returnCh)`
- `PoS("getMinimumBond", returnCh)`

### New write methods

- `PoS("delegate", deployerId, validatorPk, amount, returnCh)`
  - Preconditions:
    - `amount > 0`
    - `amount >= minimumBond`
    - validator exists in `allBonds`
    - validator self-bond is `> 0`
    - validator is not in `pendingWithdrawers`
    - validator effective stake cap is respected:
      - `allBonds[validatorPk] + delegatedTotals.getOrElse(validatorPk, 0n) + amount <= maximumBond`
  - Effects:
    - transfers `amount` from delegator vault to PoS vault
    - increments `delegations[delegatorPk][validatorPk]`
    - increments `delegatedTotals[validatorPk]`

- `PoS("undelegate", deployerId, validatorPk, amount, returnCh)`
  - Preconditions:
    - `amount > 0`
    - delegator has at least `amount` delegated to `validatorPk`
    - no active pending undelegation for `(delegatorPk, validatorPk)`
    - validator is not pending withdrawal
  - Effects:
    - removes `amount` from active delegation immediately
    - decrements `delegations[delegatorPk][validatorPk]`
    - decrements `delegatedTotals[validatorPk]`
    - creates `pendingUndelegations[delegatorPk][validatorPk] = (amount, blockNumber + epochLength)`
    - pending principal stops contributing to future effective stake, but remains slashable until completion

- `PoS("completeUndelegate", deployerId, validatorPk, returnCh)`
  - Preconditions:
    - pending undelegation exists for `(delegatorPk, validatorPk)`
    - `currentBlock >= unlockBlock`
    - no pending slash evidence targets `validatorPk`
  - Effects:
    - transfers cooled undelegation principal from PoS vault to delegator vault
    - removes pending undelegation entry

- `PoS("claimDelegatorRewards", deployerId, returnCh)`
  - Preconditions:
    - `delegatorRewards[delegatorPk] > 0`
  - Effects:
    - transfers accumulated delegator rewards to delegator vault
    - clears delegator reward entry

- `PoS("withdraw", deployerId, returnCh)`
  - Preconditions:
    - deployer is a bonded validator
  - Effects:
    - converts every active delegation to this validator into pending undelegation with unlock block `blockNumber + epochLength`
    - merges with an existing pending undelegation for the same `(delegator, validator)` by adding the amount and keeping the later unlock block
    - refuses with `Delegated total mismatch.` if the moved active delegation sum does not match `delegatedTotals[validatorPk]`
    - clears `delegatedTotals[validatorPk]`
    - records the validator in `pendingWithdrawers`
  - Consequence:
    - if a delegator already has an unlocked but unclaimed pending undelegation for this validator, validator withdrawal can extend the merged claim by up to `epochLength`, and the merged amount remains slashable until completion

## Wallet SDK Integration (Reference)

This section shows one practical integration pattern for a wallet SDK that can:

- submit signed deploys
- wait for finalization
- run exploratory deploys for read-only state checks

### 1) Build deploy payloads (delegate/undelegate/claim)

```ts
export function buildDelegateRho(validatorPkHex: string, amount: bigint): string {
  return `
new retCh, PoSCh, rl(\`rho:registry:lookup\`) in {
  rl!(\`rho:system:pos\`, *PoSCh) |
  for(@(_, PoS) <- PoSCh) {
    new deployerId(\`rho:system:deployerId\`) in {
      @PoS!("delegate", *deployerId, "${validatorPkHex}".hexToBytes(), ${amount}n, *retCh)
    }
  }
}
`;
}

export function buildUndelegateRho(validatorPkHex: string, amount: bigint): string {
  return `
new retCh, PoSCh, rl(\`rho:registry:lookup\`) in {
  rl!(\`rho:system:pos\`, *PoSCh) |
  for(@(_, PoS) <- PoSCh) {
    new deployerId(\`rho:system:deployerId\`) in {
      @PoS!("undelegate", *deployerId, "${validatorPkHex}".hexToBytes(), ${amount}n, *retCh)
    }
  }
}
`;
}

export function buildCompleteUndelegateRho(validatorPkHex: string): string {
  return `
new retCh, PoSCh, rl(\`rho:registry:lookup\`) in {
  rl!(\`rho:system:pos\`, *PoSCh) |
  for(@(_, PoS) <- PoSCh) {
    new deployerId(\`rho:system:deployerId\`) in {
      @PoS!("completeUndelegate", *deployerId, "${validatorPkHex}".hexToBytes(), *retCh)
    }
  }
}
`;
}

export function buildClaimDelegatorRewardsRho(): string {
  return `
new retCh, PoSCh, rl(\`rho:registry:lookup\`) in {
  rl!(\`rho:system:pos\`, *PoSCh) |
  for(@(_, PoS) <- PoSCh) {
    new deployerId(\`rho:system:deployerId\`) in {
      @PoS!("claimDelegatorRewards", *deployerId, *retCh)
    }
  }
}
`;
}
```

### 2) SDK-side transaction flow

```ts
type DeployResult = { deployId: string };

interface WalletSdk {
  deploy(rhoCode: string, opts?: { phloLimit?: number; phloPrice?: number }): Promise<DeployResult>;
  waitForFinalization(deployId: string): Promise<void>;
  exploratoryDeploy(rhoCode: string): Promise<unknown[]>;
}

export async function delegateStake(
  sdk: WalletSdk,
  validatorPkHex: string,
  amount: bigint
): Promise<string> {
  const rho = buildDelegateRho(validatorPkHex, amount);
  const { deployId } = await sdk.deploy(rho, { phloLimit: 500_000, phloPrice: 1 });
  await sdk.waitForFinalization(deployId);
  return deployId;
}

export async function undelegateWithCooldown(
  sdk: WalletSdk,
  validatorPkHex: string,
  amount: bigint
): Promise<{ requestDeployId: string; completeDeployId: string }> {
  const requestRho = buildUndelegateRho(validatorPkHex, amount);
  const request = await sdk.deploy(requestRho, { phloLimit: 500_000, phloPrice: 1 });
  await sdk.waitForFinalization(request.deployId);

  // SDK should poll pending undelegations + current block height off-chain until unlock.
  const completeRho = buildCompleteUndelegateRho(validatorPkHex);
  const complete = await sdk.deploy(completeRho, { phloLimit: 500_000, phloPrice: 1 });
  await sdk.waitForFinalization(complete.deployId);

  return { requestDeployId: request.deployId, completeDeployId: complete.deployId };
}
```

Finalization reliability note for SDKs:

- Prefer waiting against the same validator node that accepted the deploy.
- If finalization polling stalls, fallback to polling both deploy inclusion and `last-finalized-block` height until included block height is finalized.

### 3) Read/verify state from wallet UI

```ts
export function buildDelegationStateQueryRho(delegatorPkHex: string, validatorPkHex: string): string {
  return `
new ret, PoSCh, rl(\`rho:registry:lookup\`), bondsCh, effBondsCh, delCh, totalsCh, rewardsCh, pendingCh in {
  rl!(\`rho:system:pos\`, *PoSCh) |
  for(@(_, PoS) <- PoSCh) {
    @PoS!("getBonds", *bondsCh) |
    @PoS!("getEffectiveBonds", *effBondsCh) |
    @PoS!("getDelegations", *delCh) |
    @PoS!("getDelegatedTotals", *totalsCh) |
    @PoS!("getDelegatorRewards", *rewardsCh) |
    @PoS!("getPendingUndelegations", *pendingCh) |
    for (@b <- bondsCh & @e <- effBondsCh & @d <- delCh & @t <- totalsCh & @r <- rewardsCh & @p <- pendingCh) {
      ret!((
        b.getOrElse("${validatorPkHex}".hexToBytes(), 0n),
        e.getOrElse("${validatorPkHex}".hexToBytes(), 0n),
        d.getOrElse("${delegatorPkHex}".hexToBytes(), {}).getOrElse("${validatorPkHex}".hexToBytes(), 0n),
        t.getOrElse("${validatorPkHex}".hexToBytes(), 0n),
        r.getOrElse("${delegatorPkHex}".hexToBytes(), 0n),
        p.getOrElse("${delegatorPkHex}".hexToBytes(), {}).getOrElse("${validatorPkHex}".hexToBytes(), Nil)
      ))
    }
  }
}
`;
}
```

Interpretation in wallet UI:

- first value = validator self-bond (`getBonds`)
- second value = validator effective stake (`getEffectiveBonds`)
- third value = this wallet's delegated amount to validator
- fourth value = total delegated amount on validator
- fifth value = this wallet's claimable delegator rewards
- sixth value = this wallet's pending undelegation tuple `(amount, unlockBlock)` for validator (or `Nil`)

### 4) Error handling mapping (recommended)

Map these contract errors to stable SDK/user-facing codes:

- `Delegation amount must be positive.`
- `Delegation amount must be a BigInt.`
- `Delegation is less than minimum.`
- `Validator is not bonded.`
- `Validator has no active bond.`
- `Validator is pending withdrawal.`
- `Delegated total mismatch.`
- `Undelegation amount must be positive.`
- `Undelegation amount must be a BigInt.`
- `Undelegation amount exceeds delegated stake.`
- `Pending undelegation already exists for validator.`
- `No pending undelegation for validator.`
- `Undelegation cooldown not finished.`
- `Validator has pending slash evidence.`
- `No delegator rewards available.`
- `Delegation would exceed validator maximum effective bond.`

## Behavior Changes in Core Flows

### Rewards

`rewardsInfo` and `getCurrentEpochRewards` use effective bonds and split epoch rewards:

- `totalBond` is computed from `effectiveBonds`
- `activeBonds` is computed from active validators over `effectiveBonds`

This means delegation increases validator reward weight, and delegators receive on-chain rewards via `delegatorRewards`.

Reward accounting now treats these as liabilities before minting new epoch rewards:

- validator `committedRewards`
- delegator `delegatorRewards`
- `pendingUndelegations` principal

Rust runtime on-chain bond queries now call `getEffectiveBonds`, so consensus stake reads include delegated stake.

### Undelegation Cooldown

`PoS("undelegate", ...)` no longer transfers principal immediately.

- request step: removes active delegation stake and creates pending undelegation with unlock block
- pending step: principal is unlocking, excluded from future effective stake, and still slashable escrow
- completion step: `PoS("completeUndelegate", ...)` transfers principal only after cooldown
- completion refuses while slash evidence for the validator is pending, so a cooled pending undelegation cannot escape a known slash before the slash deploy runs

### Withdraw

`PoS("withdraw", ...)` no longer rejects only because delegated stake exists:

- active delegations to the withdrawing validator are converted to pending undelegations
- pending undelegations use the same `epochLength` cooldown as delegator-requested undelegation
- validator self-bond still follows the existing pending-withdrawer and quarantine flow

### Slash

`PoS("slash", ...)` now:

- transfers `selfBond + quarantinedWithdrawerBond + activeDelegatedTotal + pendingUndelegationTotalForValidator` to Coop vault
- removes slashed validator from every delegator mapping
- deletes the validator's reverse delegator index
- deletes `delegatedTotals[validatorPk]`
- removes pending undelegation claims tied to the slashed validator
- removes pending/quarantined withdrawal records tied to the slashed validator
- removes delegator reward buckets attributed to the slashed validator while preserving rewards from other validators
- deletes `allBonds[validatorPk]`, removes the validator from the active set, and clears rewards

## Mechanism Invariants

Expected invariants for valid state transitions:

1. `delegatedTotals[v] == sum(delegations[d].getOrElse(v, 0n) for all d)`
2. Delegation can only target validators with active self-bond (`allBonds[v] > 0`).
3. Delegation amount is at least `minimumBond`. A validator can admit at most `numberOfActiveValidators * 16` distinct delegators at a time; an existing delegator can add stake without consuming another slot.
4. Validator withdrawal converts positive delegated totals into pending undelegations instead of permanently blocking validator exit.
5. A validator cannot increase self-bond through `bond` after it is already bonded; effective stake cap growth is only admitted through `delegate` and checked against `maximumBond`.
6. On slash, validator self-bond, active delegated stake, and pending undelegation principal tied to that validator are slashed.
7. Reward weighting uses effective stake (`self + active delegated`), excluding pending undelegations. Active-validator selection currently caps the bonded-key list and is not stake-ranked by effective amount.
8. Undelegation request removes stake from effective bonds immediately and records unlocking principal in `pendingUndelegations`.
9. Pending undelegation principal remains slashable until `completeUndelegate` transfers it out.
10. Delegator rewards are persisted on-chain by `(delegator, validator)` until claimed or until that validator is slashed.

## Current Limitations

1. Cooldown duration is fixed to `epochLength` (no separate undelegation-parameter yet).
2. Only one pending undelegation per `(delegator, validator)` pair is allowed at a time.
3. `getDelegatorRewards` intentionally remains a flattened compatibility view; validator attribution is internal slash accounting state.
4. `maximumBond` is enforced as an effective stake cap (`self + active delegated`), not just self-bond.
5. Delegation, undelegation, and validator withdrawal change effective stake immediately. TestNet v1 should either accept this immediate-activation economic model explicitly or gate delegation rollout on an epoch-snapshot design.
6. Epoch reward distribution is bounded by the reverse validator-delegator index and the per-validator delegator cap. A reward-per-share or equivalent lazy-accounting model is still the right path before broad open delegation.
7. Pending undelegation slashability is explicit current behavior. Operators and wallets must show that unlocking stake is still slashable until completion.
8. Concurrent delegation deploys contend on the single PoS state cell. Merge-rejected delegation deploys are expected to recover through canonical deploy recovery and finalize without double application, but a deploy that loses the merge can see additional inclusion latency.
9. REST `/validators` and `/validator/{pubkey}` expose effective stake plus self-bond and delegated components. Wallets that need delegation ownership, claimable rewards, or pending undelegation state must still use the PoS query methods through exploratory deploys until dedicated REST endpoints are added.
10. Slashing confiscates delegated principal, pending undelegation principal, and credited delegator rewards tied to the validator being slashed. Rewards attributed to other validators remain claimable.

## Minimal Usage Example (Rholang)

```rho
new return, rl(`rho:registry:lookup`), posCh in {
  rl!(`rho:system:pos`, *posCh) |
  for (@(_, PoS) <- posCh) {
    @PoS!("delegate", delegatorDeployerId, validatorPk, 40n, *return)
  }
}
```

```rho
new return, rl(`rho:registry:lookup`), posCh in {
  rl!(`rho:system:pos`, *posCh) |
  for (@(_, PoS) <- posCh) {
    @PoS!("undelegate", delegatorDeployerId, validatorPk, 25n, *return)
  }
}
```

```rho
new return, rl(`rho:registry:lookup`), posCh in {
  rl!(`rho:system:pos`, *posCh) |
  for (@(_, PoS) <- posCh) {
    // Complete undelegation after unlock block is reached.
    @PoS!("completeUndelegate", delegatorDeployerId, validatorPk, *return)
  }
}
```

```rho
new return, rl(`rho:registry:lookup`), posCh in {
  rl!(`rho:system:pos`, *posCh) |
  for (@(_, PoS) <- posCh) {
    // Claim accumulated delegator rewards.
    @PoS!("claimDelegatorRewards", delegatorDeployerId, *return)
  }
}
```

## Protocol 6

*Added by the ca-canary merge of 2026-11-25
([DR-139](theory/cost-accounting-decision-records.md) item 13).*

Each genesis is a protocol-6 genesis (DR-134), so each shard runs
`casper/src/main/resources/PoSV6.rhox`. The sections above describe
the delegation of `PoS.rhox`. This section gives the delegation of PoSV6.

### Accounts

- Each pair of a delegator and a validator has one native escrow wallet.
  The escrow holds the delegated REV.
- Only `rho:rev:bondAdmin` moves REV out of an escrow, and only PoSV6
  holds that name.
- Delegator rewards are 0. Rewards belong to the REV hook
  ([P2-11](../rev-stacks/decisions/P2-11.md)).

### Flows

**Delegate.** Make one deployment that moves the REV and registers the
delegation. Replace `VALIDATOR_PUBLIC_KEY_HEX` with the public key of the
validator in hex.

```rholang
new rb(`rho:rev:bond`), deployerId(`rho:system:deployerId`),
    rl(`rho:registry:lookup`), posCh, deposited, registered,
    stdout(`rho:io:stdout`) in {
  rb!("delegate", (*deployerId, "VALIDATOR_PUBLIC_KEY_HEX".hexToBytes(), 1000n), *deposited) |
  for (@deposit <- deposited) {
    match deposit {
      (true, receipt) => {
        rl!(`rho:system:pos`, *posCh) |
        for (@(_, PoS) <- posCh) {
          @PoS!("delegate", receipt, "VALIDATOR_PUBLIC_KEY_HEX".hexToBytes(), 1000n, *registered)
        }
      }
      (false, message) => { stdout!(message) }
    }
  } |
  for (@answer <- registered) { stdout!(answer) }
}
```

1. `rho:rev:bond` `delegate` moves 1000n from your wallet to the escrow
   of the pair and answers `(true, receipt)`.
2. PoSV6 `delegate` queues the registration and answers `(true, Nil)`.
   A refusal answers `(false, text)`.
3. The close of the block admits or refuses the registration.
4. From the next block, `getDelegationOutcome` gives the outcome for the
   receipt.

**Undelegate and complete.** Get your delegator handle in your own
deployment, and give it to `undelegate`. After the cooldown, give it to
`completeUndelegate`.

```rholang
new rb(`rho:rev:bond`), deployerId(`rho:system:deployerId`),
    rl(`rho:registry:lookup`), posCh, delegatorHandleCh, answer,
    stdout(`rho:io:stdout`) in {
  rb!("delegatorHandle", *deployerId, *delegatorHandleCh) |
  for (@(true, handle) <- delegatorHandleCh) {
    rl!(`rho:system:pos`, *posCh) |
    for (@(_, PoS) <- posCh) {
      @PoS!("undelegate", handle, "VALIDATOR_PUBLIC_KEY_HEX".hexToBytes(), 400n, *answer)
    }
  } |
  for (@result <- answer) { stdout!(result) }
}
```

1. `undelegate` moves the amount from your active stake to a pending
   entry. The entry unlocks `epochLength` blocks later.
2. After the unlock, call `completeUndelegate` with the handle, the
   validator key and a return channel.
3. The next close pays the amount to the wallet of the delegator.

### Term shapes

| Call | Arguments | Answer |
|---|---|---|
| `rho:rev:bond` `delegate` | `(deployerId, validatorPk, amount)` | `(true, receipt)` or `(false, text)` |
| `rho:rev:bond` `delegatorHandle` | `deployerId` | `(true, handle)` or `(false, text)` |
| `rho:rev:bond` `delegationBalance` | `(delegatorPk, validatorPk)` | `(true, amount)` or `(false, text)` |
| PoSV6 `delegate` | `receipt, validatorPk, amount, returnCh` | `(true, Nil)` or `(false, text)` |
| PoSV6 `undelegate` | `handle, validatorPk, amount, returnCh` | `(true, Nil)` or `(false, text)` |
| PoSV6 `completeUndelegate` | `handle, validatorPk, returnCh` | `(true, Nil)` or `(false, text)` |
| PoSV6 `claimDelegatorRewards` | `handle, returnCh` | `(false, text)`. Delegator rewards are 0, so the answer is never `(true, Nil)`. |
| PoSV6 `getDelegationOutcome` | `receipt, returnCh` | `(true, Nil)`, `(false, text)` or `Nil` |

The `rho:rev:bond` commands take three arguments: the command, the
argument and a return channel. Each amount is a `BigInt`, for example
`1000n`.

### Synchronous refusals

Each call answers on its return channel in the same deployment.

| Call | Texts, in the order of the checks |
|---|---|
| `rho:rev:bond` `delegate` | "expected a tuple of 3", "the delegator must be the deployer's own deployer id", "the delegator must hold the enclosing seal", "a delegation deposit is refused while the block closes", "expected a public key as bytes", "Amount must be positive value", "Insufficient funds" |
| `rho:rev:bond` `delegatorHandle` | "expected the delegator's deployer id", "the delegator must hold the enclosing seal" |
| PoSV6 `delegate` | "expected a delegation receipt from rho:rev:bond", "The delegation receipt is for another validator.", "Delegation amount must be a BigInt.", "Delegation amount must be positive.", "Delegation is less than minimum." |
| PoSV6 `undelegate` | "Unknown delegator handle", "Undelegation amount must be a BigInt.", "Undelegation amount must be positive.", "Pending undelegation already exists for validator.", "Undelegation amount exceeds delegated stake." |
| PoSV6 `completeUndelegate` | "Unknown delegator handle", "No pending undelegation for validator.", "Undelegation cooldown not finished.", "Validator has pending slash evidence." |
| PoSV6 `claimDelegatorRewards` | "Unknown delegator handle", "No delegator rewards available." |

PoSV6 `delegate` queues each refusal that follows a valid receipt. The
close records the text as the outcome of the receipt and returns the
deposit.

### Outcomes that the close records

`getDelegationOutcome` answers `(true, Nil)` for an admitted receipt. It
answers `(false, text)` for a refused receipt, with one of these texts:

| Text | Cause |
|---|---|
| "Validator is not bonded." | The validator has no key in `allBonds`. |
| "Validator has no active bond." | The self bond of the validator is `0n`, for example after a slash. |
| "Validator is pending withdrawal." | The validator has a pending withdrawal, also one from the same block. |
| "Delegation would exceed validator maximum effective bond." | The sum of the self bond, the delegated total and the amount is more than `maximumBond`. The delegated total includes the amounts that the same close admitted before. |
| "Validator delegator limit reached." | The delegator is new, and the validator has `numberOfActiveValidators * 16` delegators. The count includes the delegators that the same close added before. |
| "The delegation escrow does not cover this delegation." | The escrow holds less than the amount plus the committed REV of the pair. The committed REV is the active stake, the pending stake, the payments that wait in the queue and the amounts that the same close admitted. |
| A text of the synchronous table | PoSV6 `delegate` queued the refusal. |

Before a close settles the receipt, `getDelegationOutcome` answers `Nil`.

### Getters

| Getter | Answer |
|---|---|
| `getBonds` | `allBonds`: `Map[ValidatorPk, BigInt]` of self bonds. A slashed validator stays at `0n`. |
| `getEffectiveBonds` | `Map[ValidatorPk, BigInt]`: each positive self bond plus its delegated total |
| `getDelegations` | `Map[DelegatorPk, Map[ValidatorPk, BigInt]]` |
| `getValidatorDelegators` | `Map[ValidatorPk, Map[DelegatorPk, Nil]]` |
| `getDelegatedTotals` | `Map[ValidatorPk, BigInt]` |
| `getPendingUndelegations` | `Map[DelegatorPk, Map[ValidatorPk, (BigInt, Int)]]`: the amount and the unlock block |
| `getDelegatorRewards` | `{}` |
| `getDelegationOutcome` | See the outcomes above. |
| `getWithdrawers` | `Map[ValidatorPk, (BigInt, Int)]`: the stake in quarantine and the latest quarantine end |
| `getRewards` | `Map[ValidatorPk, BigInt]` with `0n` for each bonded key |
| `getMinimumBond`, `getMaximumBond` | `BigInt` |
| `getNumberOfActiveValidators` | `Int` |
| `getMaximumDelegatorsPerValidator` | `Int`: `numberOfActiveValidators * 16` |

### Differences from the PoS of `ca-canary`

In the Source column, "F" is Greg's F1R3Lang cost-accounting paper in the
publications repository, and "F:550" is its line 550.

| # | Difference | Source |
|---|---|---|
| 1 | Move the REV with `rho:rev:bond` `delegate` in your own deployment. Then give the receipt to PoSV6 `delegate`. | Decisions 70 and 72 ([FX-11](../rev-stacks/decisions/FX-11.md)), decision 84 ([FX-8b.md:143](../rev-stacks/decisions/FX-8b.md)) |
| 2 | The close of the block admits or refuses a delegation. From the next block, `getDelegationOutcome` gives the result for your receipt. | Decision 72 ([FX-11](../rev-stacks/decisions/FX-11.md) decision 5) |
| 3 | Get your delegator handle from `rho:rev:bond` `delegatorHandle`. Give the handle to `undelegate`, `completeUndelegate` and `claimDelegatorRewards`. | Decision 73 ([FX-11](../rev-stacks/decisions/FX-11.md)), decision 87 ([FX-8b.md:143](../rev-stacks/decisions/FX-8b.md)), DR-139 item 13 |
| 4 | The close of the block pays a completed undelegation to the wallet of the delegator. | F, decision 54 (F:550), decision 72 ([FX-11](../rev-stacks/decisions/FX-11.md)), DR-139 item 13 |
| 5 | Delegator rewards are 0. `claimDelegatorRewards` refuses with "No delegator rewards available.". | [P2-11](../rev-stacks/decisions/P2-11.md), DR-139 item 13 |
| 6 | Each delegation stays in the native escrow of its pair. PoSV6 has no PoS vault methods. | [P2-11](../rev-stacks/decisions/P2-11.md) |
| 7 | A slash moves the bond, the withdrawn stake in quarantine and the delegated stake to the compute wallet. | P2-11 decision 1, DR-139 item 13 |
| 8 | After a slash, `getBonds` shows the validator with the stake `0n`. | P2-11 decision 4 |
| 9 | A block keeps at most one deployment that registers a delegation or completes an undelegation. The executor gives a second such deployment in the same block the outcome `Conflicted`. That deployment changes no escrow and no delegation. Send it again. One deployment can register more than one delegation. | DR-139 item 13 |
| 10 | A stake is a `BigInt`, for example `1000n`. PoSV6 refuses an `Int` stake with "Bond amount must be a BigInt.". | DR-138 item 22, P2-11 decision 4 |
| 11 | `getCurrentEpochRewards` and `getRewards` give `0n` for each validator. | The PoS of `dev` |
| 12 | The active set comes from the bonded keys. | P2-11 decision 4 |
| 13 | PoSV6 refuses a receipt for another validator and a delegation that the escrow does not cover. It settles each receipt once. A second registration of the same receipt changes nothing. | Decision 84 ([FX-8b.md:143](../rev-stacks/decisions/FX-8b.md)), FX-11 decision 7 (for bonds), DR-139 item 13 |
| 14 | The close returns escrow REV that no admitted delegation uses. | The amendment of decision 72 (FX-11 decision 6, for bonds), DR-139 item 13 |
| 15 | After a validator withdraws, your delegation to it is a pending undelegation. `undelegate` then refuses with "Pending undelegation already exists for validator." or "Undelegation amount exceeds delegated stake.". | DR-139 item 13 |
| 16 | The legacy vault API reads balances. A vault transfer and the authorization keys refuse with a message. | Decision 70, FX-11 decision 2 (amended) |
| 17 | PoSV6 refuses a delegation to a slashed validator with "Validator has no active bond.". | DR-139 item 13 |
| 18 | If the validator withdraws in the same block, PoSV6 refuses the delegation with "Validator is pending withdrawal.". | DR-139 item 13 |
| 19 | Until step B6 of the rev-stacks plan, the protocol-6 engine runs no slash deployment. Until then, `completeUndelegate` does not refuse with "Validator has pending slash evidence.". | DR-139 item 13 |
| 20 | PoSV6 refuses a name that is not a delegator handle with "Unknown delegator handle". | DR-139 item 13 |
| 21 | If your wallet holds too little REV, `rho:rev:bond` `delegate` refuses with "Insufficient funds". | DR-139 item 13 |
| 22 | `getDelegationOutcome` gives `(true, Nil)` for an admitted receipt, `(false, text)` for a refused receipt, and `Nil` before a close settles the receipt. | DR-139 item 13 |
| 23 | Code that the close of a block runs cannot make a delegation deposit. `rho:rev:bond` `delegate` refuses it with "a delegation deposit is refused while the block closes". | DR-139 item 13 |
