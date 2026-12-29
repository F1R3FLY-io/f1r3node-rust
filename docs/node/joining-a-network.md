# Joining an Existing Network

How a node that was not part of a shard's genesis joins it, catches up, and —
optionally — becomes a validator.

A node that starts with an empty data directory and a `--bootstrap` address
does not replay the chain from genesis. It fetches the network's last approved
state and the recent blocks around it (Last Finalized State, or LFS), then
starts following the tip. The history below that point is deliberately not
imported.

## What a joiner needs

| Flag | Purpose |
|---|---|
| `--bootstrap` | Address of a node already in the network (see below) |
| `--host` | The address **other nodes** use to reach this one |
| `--protocol-port` | Protocol port to listen on (default 40400) |
| `--discovery-port` | Discovery port to listen on (default 40404) |
| `--allow-private-addresses` | Required when peers advertise private or container addresses — a LAN, a Docker network, or a tunnel |
| `--no-upnp` | Skip UPnP port mapping; use when you have mapped ports yourself |
| `casper.genesis-block-hash` (config) | **Required.** The shard's genesis block hash, from a shard member's `GET /api/status` `chainId`. Pins the joiner to that chain from startup; a joiner without it refuses every starting block |

The bootstrap address is an `rnode://` URL:

```
rnode://<nodeId>@<host>?protocol=<port>&discovery=<port>
```

`<nodeId>` is the peer's TLS-derived identity, not a name you choose. Read it
from that peer's `GET /api/status`, whose `address` field is exactly this URL.

`--host` is what the joiner advertises about itself. Peers dial it back on the
handshake, so it must be an address they can actually reach. Getting this wrong
is the usual cause of a node that connects out but never receives anything.

## What a joiner trusts

The genesis hash in `casper.genesis-block-hash` is the trust root of a joiner.
The bootstrap only serves data. The joiner checks that data against the pinned
genesis and the signatures of the shard's validators, so any peer can serve
it.

The starting block (the anchor) comes with a proof. Before the joiner
downloads anything, it checks the proof:

1. The genesis commitment in the proof gives the pinned genesis hash, and the
   genesis bonds match that commitment. The genesis bonds are the first
   committee.
2. Each committee handoff record holds against the committee before it. A
   quorum of the previous committee signed blocks that name the new committee.
   The proof names the epoch of the last record up to the anchor. The joiner
   gets the records from the peer that sent the anchor, in pages of at most 64
   records, oldest first, and checks each page before it asks for the next.
   The records go from genesis to the anchor, so the joiner knows the committee
   in force at the anchor.
3. The bonds of the anchor are in that committee, with equal stakes.
4. A quorum of that committee signed the anchor or blocks that build on it.
   The quorum is weighed as finality weighs it.

The fault-tolerance threshold and the epoch length these checks use are the
shard's: the joiner fetches the pinned genesis block and reads them from its
state, never from its own configuration.

The joiner refuses an anchor that fails a check and asks again. A short refusal
is normal right after a committee change: the anchor can be newer than the
record of that change.

After the check, the joiner downloads the blocks below the anchor and the
state. It checks the blocks against their hash chain and the state against the
post-state root of the anchor. Each block commits its own finalized floor,
which every validator checked, so the joiner takes its finality from the
blocks.

The check does not protect against keys of validators that left the shard. A
quorum of old keys can sign a different history after its validators withdraw.
A node that joins long after can not tell the two histories apart. Join from a
shard that is still running, and get the genesis hash from a source that you
trust.

## Starting a joiner

`docker/observer.yml` and `docker/validator4.yml` are working examples against
a shard started from `docker/shard.yml`. Both take the bootstrap node id and
host from `docker/.env`, and both set `--allow-private-addresses` because
shard members advertise Docker hostnames.

For a node outside that Docker network, the same flags apply, with `--host` set
to an address the shard's members can reach.

## Watching the join

The join is over when the node logs its transition:

```
Making a transition to Running state. Approved #<height> (<hash>...)
```

Before that, `GET /api/status` reports `"isReady": false` and
`lastFinalizedBlockNumber: -1`, and `GET /api/ready` is the clean readiness
probe. A joiner against a healthy shard typically reaches Running in one to two
minutes after fetching on the order of a hundred blocks.

The startup line worth keeping is:

```
request_approved_state: start (block #<approved>, min_height <floor>, ...)
```

`min_height` is the floor of the imported window: `approved` minus the sum of
`max-parent-depth`, the mergeable-store GC buffer, and `deploy-lifespan`. A
joiner that keeps fetching well below its own `min_height` is not converging —
capture the logs rather than waiting it out.

## Restarting a joined node

Restart on the same data directory and the node logs `Approved block found,
reconnecting` and is back in about a second. There is no second LFS fetch.

A validator then asks its peers for the last block of its they hold. It
proposes once enough of them have answered that the shard could finalize with
it; until then propose answers `not_ready`, reason `history_incomplete`.

**Never restore a signing record from a backup.** An old record allows sequence
numbers the key has already used. The node stops with `foreign_signer` when its
peers name a block above the record. If no other process signs with the key,
stop the node, delete the record and start it again: the validator recovers
through its peers. If so many validators lose their records at once that the
rest hold no quorum, those validators cannot recover.

**Never delete the data directory of a node peers already know.** The node
identity is the TLS certificate inside it, so wiping it produces a new identity
and a full re-join, while peers keep the old one in their routing tables.

## Restoring a validator

A validator whose data is lost restores from its peers like a joiner. Its
signing record decides what happens next:

- **Record kept.** The record names the last block the key signed on this
  chain, so the validator signs above it once its peers have answered, as after
  a restart.
- **Record lost.** The node cannot know which blocks the key signed, so it
  holds its proposals (propose answers `not_ready`, reason `recovering`) and
  asks its peers to commit to the last block of it they hold. Once a quorum of
  the committee, weighed as finality weighs it, has committed, its next block
  carries a `Recovery` statement and continues above the highest block they
  committed to. `GET /api/status` reports the progress in `recovery`.

A restore of genesis starts no recovery: no block of the chain is lost. A
validator new to the chain also goes through the recovery before its first
block, since an empty record looks the same as a lost one.

## Bonding a joiner as a validator

A node can join as an observer or as a validator; the join itself is identical.
Start it in its final role rather than converting it later: a node started with
`--validator-public-key` / `--validator-private-key` that is not yet bonded
logs that it is not bonded, skips proposing, and picks up its bond when it
takes effect, with no restart. A validator key also requires
`--signing-record-path`, a file on a different volume from the data directory
that records the last block the key signed. Its first block after the bond
takes effect waits until its peers commit to its recovery (see
[Restoring a validator](#restoring-a-validator)).

Bond with the PoS contract — `rholang/examples/bond/bond.rho`, or a client that
wraps it. Three things decide whether it works:

1. **Submit the bond deploy to a bonded validator.** The joiner cannot include
   its own bond, and a node that cannot propose accepts the deploy and strands
   it: deploy queues are node-local.
2. **Fund the joiner's vault first.** A deploy pays `phlo-limit × phlo-price`
   from the deployer's vault, and a bond also moves its stake. An under-funded
   vault does not reject the deploy — the deploy is included in a block and
   fails there with
   `systemDeployError: "Deploy payment failed: Insufficient funds"`. On a
   running shard, fund it by transfer from an already-funded key; editing
   `wallets.txt` only affects a fresh genesis.
3. **Wait for two epoch boundaries.** Bonds, withdrawals and payouts apply only
   at a boundary, set by `casper.genesis-block-data.epoch-length`. Each
   boundary activates the validators picked at the boundary before it and picks
   the validators for the next epoch. A bond is picked at the first boundary
   after it and becomes active at the second. Until then it is recorded but not
   active, and `GET /api/bond-status/{pk}` reports it as not yet bonded.

Unbonding is the mirror image: the withdrawal is recorded, and the validator
leaves the bond set at the next boundary, or at the one after if it was already
picked for the coming epoch. Stake plus accumulated rewards are paid out
`casper.genesis-block-data.quarantine-length` blocks after it leaves.

**Only bond a validator you intend to keep running.** A bonded validator that
does not propose is counted in consensus while contributing nothing to it.

## When a join does not finish

- **Peers stay at 0.** The joiner cannot be dialed back. Check `--host`, and
  add `--allow-private-addresses` if the shard advertises private or container
  addresses.
- **It fetches past its own `min_height` and keeps going.** Something is
  dragging the import window below its intended floor. Keep the logs.
- **It reaches Running but a bonded validator never proposes.** Being bonded is
  not enough: the validator enters the active set at the second epoch boundary
  after its bond.
  `/api/status` reports `isValidator: true` when the node has a configured
  validator key. This field does not report current bond status.
