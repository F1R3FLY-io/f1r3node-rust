---
status: draft
---

# Protocol 7 Block State Fields

## Objective

Remove the duplicate state hash from a Protocol 7 block.
Keep the block types that Protocol 7 shares with Protocol 1.

## Problem

The v6 engine creates the blocks of a Protocol 7 shard.
A Protocol 7 block orders deploys and does not execute them.
The block attests the executed state root of an earlier block.
The v6 body extension stores that root as the attested root.

The [block creator](../casper/GLOSSARY.md#block-creator) also writes the attested root into `preStateHash` and into `postStateHash`.
[Block validation](../casper/GLOSSARY.md#block-validation) rejects a block if one of the two fields differs from the attested root.
Thus a Protocol 7 block stores one value in three fields.
The two equal state hashes suggest a state transition that the block does not make.

## Decisions

The maintainer made these decisions on 2026-12-13.

1. The change applies to Protocol 7 blocks only. The shared block types do not change.
2. `postStateHash` stays and equals the attested root. `preStateHash` becomes empty.
3. The work is on branch `ca/refactor-v6-block-state-fields`, from `ca-canary`.

## Design

### Block format

| Field | Before | After |
| --- | --- | --- |
| `preStateHash` | Attested root | Empty |
| `postStateHash` | Attested root | Attested root |
| `mergeBase` | Main parent | Main parent |
| `rejectedDeploys`, `systemDeploys`, `appliedFromScope`, body `extraBytes` | Empty | Empty |

The v6 structural check requires an empty `preStateHash`.
It continues to require that `postStateHash` equals the attested root.
The check already requires the four other fields to be empty, so they do not change.

### One reader for the state before a block

`proto_util::pre_state_hash` is the one function that gives the state before a block.
For a block with a v6 body extension, the function returns `postStateHash`.
For all other blocks, it returns `preStateHash`.

Shared code that read the `pre_state_hash` field directly now calls this function.
Each caller thus gets the same root for a Protocol 7 block as before this change.
Protocol 1 behavior does not change.

### Proposer result

The v6 engine returns an empty pre-state hash with the created block.
The self-created block check compares the returned hashes with the block fields, so the two must agree.

### API

The block API continues to report the attested root in `preStateHash` and in `postStateHash` of a Protocol 7 block.
The API reads the pre-state value through the shared function.
A read at the pre-state of a Protocol 7 block continues to use the attested root.

One reported value changes.
The API calculates `blockSize` from the serialized block.
The serialized block no longer contains the pre-state hash, so `blockSize` is 34 bytes smaller for a 32-byte root.

## Not changed

- **`mergeBase`.** The finality floor, the deploy lifecycle walk, and the soak observer follow `mergeBase` to find the state parent of a block. Each refuses a block that has more than one parent and no `mergeBase`. A Protocol 7 block can have more than one parent, so the field stays.
- **The shared protobuf messages.** Protocol 1 uses each field that this document names.
- **The block hash scheme.** The preimage carries a length for each field, so an empty `preStateHash` is unambiguous.

## Compatibility

The block hash of a Protocol 7 block covers `preStateHash`.
A node with this change rejects the Protocol 7 blocks of a node without it, and the reverse.
A Protocol 7 shard thus needs a fresh genesis to take this change.
Protocol 7 activation is in the Testing state, and no production shard runs Protocol 7.

### Rollout

This change does not change genesis creation.
The chain ID of a shard is its genesis hash.
A genesis ceremony with the same inputs and a fixed deploy timestamp can thus produce the old chain ID.
Old and new nodes would then share a chain ID and reject the blocks of each other.

Do these steps for each Protocol 7 test shard that takes this change:

1. Change one genesis input, for example the deploy timestamp.
2. Create the new genesis.
3. Compare the new genesis hash with the genesis hash of the old shard.
4. Start the replacement shard only if the two hashes are different.

## Verification

- Unit tests of the v6 structural check: an empty `preStateHash` passes, and a block that carries a pre-state hash fails.
- Unit tests of `proto_util::pre_state_hash` for a block with and without the v6 body extension.
- The [Protocol 7 verification package](../../formal/rocq/protocol7/README.md) models the selection of the post-state root. The [verification record](../cbc-evidence/protocol-7-pr-1376.md) gives the checks that ran.
- The existing v6 test suite and the Protocol 7 integration legs of the Heavy Pipeline.
