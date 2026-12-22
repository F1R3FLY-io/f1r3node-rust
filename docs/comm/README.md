> Last updated: 2026-10-16

# Crate: comm (P2P Networking)

**Path**: `comm/`

P2P networking with Kademlia DHT discovery, custom TLS transport, and connection management.

## Network Stack

```
P2P Layer (PacketHandler)
    |
RP Layer (Remote Protocol - connection lifecycle)
    |
Transport Layer (TLS/gRPC - encrypted channels)
    |
Discovery Layer (Kademlia DHT - peer finding)
```

## Peer Identity

```rust
pub struct PeerNode {
    pub id: NodeIdentifier,   // 32-byte hex-encoded node ID
    pub endpoint: Endpoint,   // host, tcp_port, udp_port
}
// URI format: rnode://hexid@host?protocol=8080&discovery=8081
```

## Kademlia DHT Discovery

**`KademliaNodeDiscovery`**:
1. Identify sparsest distance buckets
2. Create target keys that differ at specific bit positions
3. Query random peers for nodes near targets (Lookup RPC)
4. Filter and add discovered peers

**`PeerTable`** -- k-bucket routing table:
- 256 buckets (XOR distance metric), k=20, alpha=3
- LRU with stale peer replacement via ping

**gRPC Kademlia service** (port 40404):
- `SendPing` / `SendLookup` RPCs
- Network ID validation prevents cross-network discovery
- Kademlia messages do not carry the chain identity. A peer that is refused for another chain is evicted from the routing table and suppressed from rediscovery for 5 minutes (see [Chain identity](#chain-identity)).

## TLS Transport

**Custom verification**: `HostnameTrustManager` extracts P256 public key from peer certificate, derives F1R3FLY address (Keccak256), and matches against advertised identity. Prevents MITM without a CA.

**`TransportLayer` trait**:
- `send(peer, msg)`, `broadcast(peers, msg)`, `stream(peer, blob)`, `disconnect(peer)`
- Helpers: `send_with_retry()`, `send_to_bootstrap()`

## Connection Management

```rust
pub struct ConnectionsCell {
    pub peers: Arc<Mutex<Connections>>,
}
```
- `add_conns()`, `remove_conns()`, `refresh_conn()`, `random(max)`

## Remote Protocol (RP)

**Protocol messages**: `Heartbeat`, `ProtocolHandshake`, `ProtocolHandshakeResponse`, `Disconnect`, `Packet`

**Connection lifecycle**:
1. Local sends `ProtocolHandshake` with network_id and chain_id
2. Peer validates network_id and chain_id before it acknowledges the message, then responds with `ProtocolHandshakeResponse`
3. Connection added to `ConnectionsCell`
4. Periodic `Heartbeat` for liveness
5. Explicit `Disconnect` on teardown. A `Disconnect` from a peer that is not connected is ignored and does not change connection logs or metrics.

**Fan-out**: `broadcast` and `stream_mult` fail only when the message reached no peer. One refusing or unreachable peer does not fail the operation for the other peers.

### Chain identity

A relaunched network can reuse its `networkId`, so `networkId` cannot separate two launches. A node that kept the state of the previous chain would pass the `networkId` check and push blocks of a chain that no longer exists (issue #13). The chain identity separates the two launches.

**Value**: the hash of the shard's genesis block, held in `ChainIdCell` (`rp/chain_id.rs`). It is write-once: a second, different value stops the node.

**Wire**: `Header.chainId` (unary messages) and `ChunkHeader.chainId` (streams). An empty value means that the sender does not know its chain yet.

**When a node learns its identity**:
- Restart on existing data: from storage, at startup (`node/src/rust/runtime/setup.rs`).
- First launch: when the node enters the Running state (`engine::transition_to_running`).
- Joining node: adopted from the header of a unary message from the configured bootstrap peer. The restore verifies the adopted value when it publishes the genesis hash that it established, before its replay. A stream sender is also bound to the TLS certificate. But adoption does not need streams: the handshake response and the heartbeats of the bootstrap are unary.

**Where the genesis hash comes from**: `BlockDagKeyValueStorage::genesis_hash` gives the value. It is the held height-0 block, or the hash that the node learned and recorded with `record_genesis_hash`. The register is write-once and persists across restarts. A node that ran the genesis ceremony, or restored from a genesis-anchored approved block, holds the genesis block. The identity is never the hash of the approved block or of a snapshot anchor.

**Who can give a restored node its genesis hash**: a node that restored from an approved block above genesis holds no height-0 block. It learns the hash from the bootstrap's `FloorCacheResponse`. The node ignores a `FloorCacheResponse` from any other peer. It also does not record a shipped hash that differs from an identity adopted from the bootstrap. The record is write-once, so a wrong record would cut the node off from its network until a resync.

**What else the response carries on protocol 7**: `executions` holds one entry for each requested block that the bootstrap holds: the canonical position, the state root, and the hash of the block that cites the execution record. An empty citer hash means that the block has no cited execution on the bootstrap. A joining node uses these entries to import the executor checkpoint. The field is empty on protocol 1. See the [restore design](../designs/protocol-7-execution-repairs.md#3-restore-execution-without-moving-the-lfb).

**A node does not run without its identity**: `transition_to_running` publishes the genesis hash from storage before the node enters the Running state. It fails if the hash is missing or unreadable, or if it differs from an identity that the node already published. An identity adopted from the bootstrap does not replace the stored genesis hash, because nothing has verified it yet. A restart on data without a genesis hash fails at startup, so the operator must resync the node.

**A restore and its identity**: a restore anchored above genesis asks the bootstrap for the hash again for up to 5 minutes. If it still did not learn the hash, the restore fails before its replay, and the bounded restore retry asks for the approved state again. A restore publishes the hash as soon as it has it, before its replay and before it creates Casper. A conflict with an identity adopted from the bootstrap stops the restore at that point. The restore is not retried: the chain identity and the `networkId` stay fixed while the process runs, so every retry fails the same way.

**Before a node knows its identity**: a joining node does not need its identity to start. Until it adopts or publishes one, it sends an empty chain identity, and its handshakes, heartbeats, and requests are pulls.

**What the identity does not prove**: a peer names its chain in a header, and nothing checks that claim against block content. The check stops a node that runs with the state of another chain by mistake. It does not stop a peer that names this node's chain falsely. Block validation stays the defense against such a peer: it keeps blocks of another chain out of the DAG. It does not prevent the cost of buffering such blocks and fetching their dependencies.

**Decision rules** (`ChainIdCell::check`):

| Peer's chain_id | Pull (requests, handshake, heartbeat, disconnect) | Push (blocks, gossip, responses) |
| --- | --- | --- |
| Same as ours | accepted | accepted |
| Different from ours | refused | refused |
| Empty | accepted | refused |
| Ours not known yet | accepted | accepted |

Each packet declares its pull or push class beside its wire tag in `impl_packet!` in `models/src/rust/casper/protocol/packet_type_tag.rs`.
The macro generates packet conversion and class lookup from these declarations.
Control messages without a packet (handshake, heartbeat, disconnect) are pulls. These request types are also pulls:

- `ApprovedBlockRequest`, `BlockRequest`, `HasBlockRequest`, `ForkChoiceTipRequest`, `StoreItemsMessageRequest`, `MergeableEntryRequest`, `FloorCacheRequest`
- snapshot requests: `GetSnapshotChunkRequest`, `HasSnapshotRequest`
- write-ahead log (WAL) payload requests: `GetWalPayloadRequest`, `HasWalPayloadRequest`

A joining node sends the snapshot and WAL payload requests before it knows its chain.
An unknown packet tag counts as a push.

**Where the check runs**:

| Path | Site | Effect |
| --- | --- | --- |
| Unary message (all types) | `TransportLayerService::send` | refused before it is acknowledged or enqueued; the sender gets gRPC status `FailedPrecondition`, which maps to `CommError::WrongChainId` |
| Chunk stream | `StreamValidation` in `grpc_transport_receiver.rs`, applied after every chunk and at the end of the stream | the stream is cut at the first chunk that fails, and its data is released |
| Queued message (unary or stream) | per-peer queue in `TransportLayerService`, just before dispatch | dropped if the chain identity became known while the message waited and now refuses it |

Each stream gets its own `StreamValidation`. It holds the `networkId`, the stream size limit, and the node's shared `ChainIdCell`, not a copy of it. The checks thus do not depend on the thread that polls the stream, and an identity learned while a stream is open applies to the rest of the stream. A stream has exactly one header chunk, and it must come first. A data chunk before the header, or a second header, stops the stream.

**What a node does with a refusal**:

| Refused message | Action |
| --- | --- |
| Our handshake (`find_and_connect`) | evict the peer from the routing table at once and suppress its rediscovery for 5 minutes |
| Our heartbeat (`clear_connections`) | evict the peer from the connections at once, without a failure streak. Also remove the peer from the routing table and close its channel. |
| Our broadcast (`send_packet_to_peers`) | drop the peer from the connections and close its channel |
| Our stream (`stream`, `stream_mult`) | log the refusal. The stream result does not reach the caller, so the next heartbeat to the peer is refused and evicts it, at most one `cleanup-interval` later. |
| Our request with retry (`send_with_retry`, for example `ApprovedBlockRequest`) | stop retrying and return the error |

`CommError::WrongNetwork` (a `networkId` mismatch, gRPC status `PermissionDenied`) gets the same handling. A refused stream gets the same gRPC status as a refused unary message, so the sender gets `WrongChainId` or `WrongNetwork` for it too, not a generic error.

**Pinned bootstrap**: the configured bootstrap peer stays in the routing table after a failure, so the node can find it again. A refusal is the exception: after `WrongNetwork` or `WrongChainId`, `find_and_connect` and `clear_connections` evict the pinned bootstrap too. A timeout and all other errors keep the pin. The network ID comes from configuration, and the chain identity is write-once. So a bootstrap on another network or chain cannot serve this node until one of the two nodes restarts. Until then, a dial every `lookup-interval` only adds refusals to the logs of both nodes. A joining node does not get `WrongChainId` from its bootstrap: it sends an empty chain identity, and a handshake or a heartbeat is a pull.

**Known peers**: a node saves the peers it is connected to in `<data-dir>/known-peers`, one `rnode://` address per line, after each discovery iteration in which the set changed. An empty set does not overwrite the file, so an isolated node keeps its last good peers. At start the node loads the file, and while it has no connections the discovery loop adds the saved peers to the routing table before each lookup. A restarted node can therefore rejoin through its former peers when its bootstrap peer is down. Saved peers are not pinned: an unreachable one leaves the routing table by the normal failure streak, and a refused one is skipped while its rediscovery is suppressed. A node without the file, for example a fresh one, starts from its bootstrap peer only.

**Rollout**: this is a breaking protocol change. A node without it names no chain, so every push from it is refused. All nodes of a network must upgrade together. There is no compatibility setting.

**Known gaps**:
- Before a node learns its identity (for example during the genesis ceremony), it accepts any peer. A peer of another chain that connects in that window is dropped by the first refused heartbeat or broadcast after the identity is known.
- A peer on an older build names no chain. Its handshake and heartbeat are pulls and are accepted, so it stays connected, and its pushes are refused. Each refused push costs one check before the message is enqueued, so the cost is bounded, but the receiver does not penalize or disconnect the peer. Unary and stream senders are both bound to the TLS certificate, so the receiver knows the sender. But a fresh node also names no chain, and it can send a push, for example a response to a request. A penalty for an unnamed push would disconnect fresh nodes.

## Stream Processing (Large Payloads)

**`Chunker`** splits large messages:
- Compress if content > 500KB
- Split into fragments (max_message_size - 2KB buffer)
- Header chunk with metadata + data chunks
- Circuit breaker pattern for error detection: the receiver checks the `networkId`, the chain identity, and the size limit after every chunk (see [Chain identity](#chain-identity))

## UPnP

`assure_port_forwarding(ports)` -- Discovers UPnP gateways, maps TCP ports with "F1r3fly" description. Falls back to AWS/WhatIsMyIP for external IP.

## Metrics

Sources: `f1r3fly.comm.rp.connect`, `f1r3fly.comm.rp.handle`, `f1r3fly.comm.discovery.kademlia`, `f1r3fly.comm.rp.transport`

Counters: connect, disconnect, ping, lookup, send, chain-id.refused (messages refused for chain identity, by source `f1r3fly.comm.rp.transport`). Histograms: connect-time, ping-time, lookup-time, send-time.

## Tests

19 test files in `tests/`: transport specs (stream_handler, grpc_transport, transport_layer, uri_parse), discovery specs (distance, kademlia_rpc, kademlia, peer_table), RP specs (find_and_connect, clear_connections, connect, connections), `who_am_i_spec.rs`. Chunker includes inline unit tests.

**See also:** [comm/ crate README](../../comm/README.md)

[← Back to docs index](../README.md)
