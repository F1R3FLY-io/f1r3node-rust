# New P0/P1 findings — 2026-12-31 audit
These 15 findings were filed as new issues in `F1R3FLY-io/f1r3node-rust` on 2026-12-31 (#1561–#1575). Each section is the corresponding issue body. Priorities are audit proposals. All findings were verified by direct code reading at the pinned refs and de-duplicated against the existing tracker; the companion `findings/` reports carry the dedupe logs and open questions.

---

## [#1561](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1561) — [P0] Inbound compressed stream restores to an uncapped header-declared length (remote memory exhaustion)

**Priority:** P0 — Critical
**Category:** bug, security (suggested labels: `bug`, `security`)

**Refs audited:** `master` `3fe59ddf467b4fa86dd6f85878032674d0bc3a18`; `ca-release`
`f8553bcb8c646b8f2541386146e87b6d18dce375`; `ca-canary`
`b7294a208bdeef786ddf216c4f9dc4ebb0a4d5d5`. The stream, compression, cache and
server code cited below is byte-identical on all three refs
(`stream_handler.rs`, `compression.rs`, `packet_ops.rs`, `f1r3fly_server.rs` have the
same SHA-256; `grpc_transport_receiver.rs` differs only by an unrelated `chain_id`
hunk). rholo reference: `origin/dev` `54bcb4c041f63dd7fbd5042de56acbf610bf3f8d`.

## Summary

An inbound compressed transport stream can make the receiving node allocate and
decompress an arbitrary declared length — up to `i32::MAX` (about 2 GiB) — from a tiny
wire payload. The decompressed-length check in `StreamHandler` only covers uncompressed
streams, and the receiver's `grpc-max-recv-stream-message-size` limit is checked against
bytes received on the wire, not against the header's declared decompressed
`content_length`. Any peer that can open a transport stream can therefore drive a
validator or observer into memory exhaustion and an OOM kill with one or a few small
messages.

## Mechanism (code evidence)

- `comm/src/rust/transport/stream_handler.rs:393` (`to_result`): the length check is
  guarded by `!compressed`; a compressed stream passes `to_result` with any
  `content_length`.
- `comm/src/rust/transport/stream_handler.rs:440-458` (`decompress_content`): calls
  `Compression::decompress(&raw, content_length as usize)` (line 447) with no upper
  bound and no non-negative check; a negative `i32` wraps to a huge `usize`.
- `shared/src/rust/shared/compression.rs:38-56`: checks only that the varint inside the
  payload equals the declared length (line 48), then calls
  `lz4_flex::decompress(compressed_data, decompressed_length)` (line 55).
  `lz4_flex::decompress` allocates `Vec::with_capacity(min_uncompressed_size)` before
  decompressing (`lz4_flex 0.11.6` `src/block/decompress.rs:508-516`; version pinned in
  `Cargo.lock:3528-3533`, checksum `373f5ece…` matches the crate source).
- `comm/src/rust/transport/grpc_transport_receiver.rs:58-85` (`StreamValidation::check`):
  the stream circuit breaker checks only `streamed.read_so_far > self.max_size`
  (line 82), i.e. wire bytes; `max_size` is `grpc-max-recv-stream-message-size`
  (default `256M`, `node/src/main/resources/defaults.conf:65`). No check compares the
  header's declared `content_length` with that or any decompressed cap.
- `comm/src/rust/transport/stream_handler.rs:27-40`: `Header.content_length` is an
  `i32` taken straight from the stream header chunk (line 33).
- Concurrency: the receiver runs `max-message-consumers` (default 400,
  `defaults.conf:75`) blob consumers per peer and buffers up to 128 `StreamMessage`s per
  peer (`comm/src/rust/transport/grpc_transport_receiver.rs:217-218`); each restore
  task can allocate the declared length.

## Impact and conditions

- Remote memory exhaustion / OOM kill of a node exposing the protocol port (default
  bind `0.0.0.0`, default `network-id = "testnet"`, `defaults.conf:22`). A handful of
  concurrent streams each declaring ~2 GiB is enough to exhaust an 8–16 GiB node.
- Reaching restore requires only the transport handshake: a peer generates its own
  P-256 key and a self-signed certificate whose derived address is the sender id
  (`comm/src/rust/transport/hostname_trust_manager_factory.rs:287-315`,
  `ssl_session_server_interceptor.rs:150-200`), the stream sender id is matched to that
  certificate (`grpc_transport_receiver.rs:155-167`), and the chain-id check accepts a
  pull-class type with an empty chain id (`comm/src/rust/rp/chain_id.rs:110-145`).
  `StreamHandler::restore` decompresses before dispatching to the type-specific
  handler.
- This is a critical availability risk for validators and observers: a restarted
  validator loses its turn and consensus stalls on small shards.

## Suggested direction

Pass a decompressed-size cap (e.g. `max_stream_message_size`) into `restore` /
`decompress_content`; reject non-positive and over-cap `content_length` **before**
calling the decompressor; apply the header `content_length` check to compressed
streams as well. rholo already does exactly this: `restore` takes
`max_decompressed_size` and `decompress_content` rejects `length > max_decompressed_size`
before allocating (`comm/src/transport/stream_handler.rs:387-425` at rholo
`54bcb4c`), and the rholo receiver passes `max_stream_message_size` as that cap
(`comm/src/transport/grpc_transport_receiver.rs:619-624`). Add a regression test with
a small compressed payload declaring an oversized length, plus a negative
`content_length` case.

## Related existing issues

#1508 (inbound stream cache sweep drops queued data) and #1544 (outbound block-request
coalescing/backoff) are adjacent stream issues but do not cover this. Searches for
`decompress content_length`, `lz4 stream`, `compressed stream`, `stream size` and
`memory exhaustion` found no matching issue or PR.

## Non-claims

Static code review at the pinned SHAs; no f1r3fly build or runtime exploit was run. The
`lz4_flex` allocation behaviour was confirmed from the pinned 0.11.6 crate source.

## Security note

`SECURITY.md` asks for private vulnerability reporting. The repository owner asked for
this audit's findings to be filed publicly; this text gives the mechanism, conditions,
impact and fix direction without a step-by-step exploit payload.

---

## [#1562](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1562) — [P1] Inbound transport stream intake lacks aggregate byte, concurrency and chunk bounds

**Priority:** P1 — High
**Category:** bug, security (suggested labels: `bug`, `security`)

**Refs audited:** `master` `3fe59ddf467b4fa86dd6f85878032674d0bc3a18`; `ca-release`
`f8553bcb8c646b8f2541386146e87b6d18dce375`; `ca-canary`
`b7294a208bdeef786ddf216c4f9dc4ebb0a4d5d5` (cache/server/receiver code is the same on
all three; the receiver differs only by an unrelated `chain_id` hunk). rholo
reference: `origin/dev` `54bcb4c041f63dd7fbd5042de56acbf610bf3f8d`.

## Summary

Inbound transport streams are buffered in one shared `StreamCache` with no
byte-denominated or concurrency-denominated budget. The only bounds are a 4096-entry
count, a 120-second TTL on the key timestamp, and a per-stream wire cap of
`grpc-max-recv-stream-message-size` (default 256 MiB). There is no cap on concurrent
inbound streams beyond 48 HTTP/2 streams per connection (connections themselves are not
capped), no per-chunk accounting including headers, no blob-slot semaphore, and a peer
can leave partial streams in the cache for the TTL. This is a remote memory-exhaustion
and backpressure risk distinct from the decompressed-length issue filed separately.

## Mechanism (code evidence)

- `comm/src/rust/transport/packet_ops.rs:14,22-23,26-80`: `StreamCache` is a
  `DashMap<String, Vec<u8>>`; cleanup removes keys older than `PACKET_CACHE_STALE_TTL_SECS
  = 120` and evicts oldest entries above `PACKET_CACHE_HARD_MAX_ENTRIES = 4096`. No byte
  budget and no reference/liveness marker for in-flight entries.
- `comm/src/rust/transport/stream_handler.rs:461-531` (`process_chunk`): data chunks are
  appended to the cache entry and `read_so_far` is incremented; the only circuit check
  runs after the chunk (`grpc_transport_receiver.rs:82-84`), so an uncompressed stream
  can buffer up to the wire limit before end-of-stream validation.
- `comm/src/rust/transport/grpc_transport_receiver.rs:217-218`: per-peer tell buffer 512
  and blob buffer 128 `StreamMessage`s; `PEER_BUFFER_HARD_MAX_ENTRIES = 1024` (line 221).
  Each blob message restores/decompresses in a spawned task bounded by
  `max-message-consumers = 400` (`defaults.conf:75`), with no blob-slot budget.
- `comm/src/rust/transport/f1r3fly_server.rs:44`: `HTTP2_MAX_CONCURRENT_STREAMS = 48`
  per connection; the accept loop spawns a task per TCP connection with no semaphore
  (lines 215-235, 278-360) and `shared/src/rust/grpc/grpc_server.rs:122` binds on
  `0.0.0.0`.
- `node/src/main/resources/defaults.conf:60,65,75`: `grpc-max-recv-message-size = 256K`,
  `grpc-max-recv-stream-message-size = 256M`, `max-message-consumers = 400`.

## Impact and conditions

- A remote peer can keep many inbound streams open at close to the per-stream wire cap
  across uncapped connections; each entry can hold up to 256 MiB and lingers for 120 s
  (or until 4096-entry overflow) even when its handler never runs. Memory grows without
  a byte-denominated ceiling and can OOM a node during catch-up bursts or under a
  stream flood.
- Interacts with #1508 (entries are swept while queued messages still need them) and
  with the decompression allocation issue filed separately; bounding intake closes both
  the slow-flood and the fast-allocation paths.

## Suggested direction

Add an aggregate in-flight stream byte budget charged per chunk (headers included) and
held until stream end/error, a bounded concurrent-stream count, a blob-slot semaphore
acquired before restore/dispatch, and a chunk-count cap. Reject over-length chunks at
`advance` with a named error. rholo's receiver has these bounds
(`comm/src/transport/grpc_transport_receiver.rs:222-269,556-586,619-638` and
`comm/src/transport/stream_handler.rs:301-336,368-386` at rholo `54bcb4c`), with a
typed `StreamWindow` in `shared/src/typed/stream.rs:50-89` (Law 132b: only a complete
stream has a result, overrun refused at the chunk).

## Related existing issues

#1508 (inbound cache sweep drops queued payloads) and #1544 (outbound block-request
queue saturation) are adjacent but cover different failure directions. Searches for
`inbound stream memory`, `stream cache`, `MAX_CONCURRENT_STREAMS`, `reassembly` and
`unbounded memory` found no matching issue or PR.

## Non-claims

Static code review at the pinned SHAs; no runtime load test was run.

## Security note

`SECURITY.md` asks for private vulnerability reporting; the owner asked for public
filing of this audit. No weaponised steps are included.

---

## [#1563](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1563) — [P1] Kademlia RPC is plaintext and unauthenticated; peer-table poisoning and arbitrary endpoint dialing

**Priority:** P1 — High
**Category:** bug, security (suggested labels: `bug`, `security`)

**Refs audited:** `master` `3fe59ddf467b4fa86dd6f85878032674d0bc3a18`; `ca-release`
`f8553bcb8c646b8f2541386146e87b6d18dce375`; `ca-canary`
`b7294a208bdeef786ddf216c4f9dc4ebb0a4d5d5` (all cited discovery/connect files are
byte-identical on all three). rholo reference: `origin/dev`
`54bcb4c041f63dd7fbd5042de56acbf610bf3f8d`.

## Summary

The Kademlia discovery RPC is served in plaintext on `0.0.0.0:40404` with no TLS, no
identity binding and no rate limit. The handler trusts the `sender` field carried in
the message body and inserts it into the routing table. Any host that can reach the
discovery port and knows the `network-id` string (default `testnet`) can inject
arbitrary peer records, evict legitimate peers, harvest the routing table from lookup
responses, and make the node dial attacker-chosen `host:port` endpoints. It also
amplifies #1378 (`unreachable_peers` is unbounded) and can stall the sequential
discovery connect loop.

## Mechanism (code evidence)

- `comm/src/rust/discovery/utils.rs:38-62`: `acquire_kademlia_rpc_server` builds the
  service with `TonicServer::builder().add_service(service)` (line 51) — no TLS and no
  interceptor. `shared/src/rust/grpc/grpc_server.rs:122` binds `0.0.0.0:<port>`.
- `comm/src/rust/discovery/grpc_kademlia_rpc_server.rs:50-103`: `send_ping` and
  `send_lookup` compare only `network_id` (lines 53, 87) and trust the `sender` node
  from the message; there is no certificate/sender binding, no rate limiter and no
  local/private-address check.
- `comm/src/rust/discovery/kademlia_handle_rpc.rs:18-51`: `handle_ping` and
  `handle_lookup` call `store.record_contact(&peer)` (lines 28, 48) for whatever the
  message names; the lookup returns routing-table peers (`kademlia_store.rs:107-131,
  168-183`, `peer_table.rs:118-130`).
- `comm/src/rust/discovery/grpc_kademlia_rpc.rs:46-66,119-180`: the client uses
  plaintext `http://{ip}:{peer.endpoint.udp_port}` to the record's host/port.
- `comm/src/rust/rp/connect.rs:525-590`: `find_and_connect` iterates every
  non-connected routing-table peer sequentially with no round time budget; a poisoned
  table multiplies dial timeouts and stalls discovery.
- `comm/src/rust/transport/f1r3fly_connector.rs:32-35` and
  `grpc_transport_client.rs:261-274`: each failed dial of a fake peer inserts a
  permanent `unreachable_peers` entry (see #1378).

## Impact and conditions

- Node reachable on the discovery port (default bind `0.0.0.0`, default
  `network-id = "testnet"`; the network id is shared configuration, not a secret).
- Peer-discovery poisoning/eviction, discovery-loop stall (liveness/partitioning),
  SSRF/port-scan dials to attacker-chosen endpoints, routing-table disclosure, and
  unbounded memory growth via #1378.
- Does not by itself forge transport `BlockMessage`s (the transport path binds sender
  to the TLS certificate); the impact is on discovery and connection management.

## Suggested direction

Serve Kademlia behind the same mutual-TLS configuration and
certificate-to-sender binding as transport; rate-limit per proven identity; reject
loopback/private/link-local resolved endpoints on ingress; cap request decode size and
the routing-table ingestion rate; give `find_and_connect` a time/room budget. rholo has
this shape: `comm/src/discovery/grpc_kademlia_rpc_server.rs:35,51,58,114,126,236-263`
(`sender_not_proven`, mutual TLS, `KeyedRateLimiter`, resolved-address guard) and
`comm/src/rp/connect.rs:20,28,40-56,161-218` (`MAX_CONNECTIONS = 1024`,
`CONNECT_ROUND_BUDGET = 30s`).

## Related existing issues

#925 (restart/rejoin only to bootstrap) and #1378 (unbounded `unreachable_peers`) are
adjacent; #437, #1297, #1277, #663 are closed issues in this area and do not cover
Kademlia authentication/poisoning. Searches for `kademlia`, `discovery spoof`,
`peer table`, `handshake`, `SSRF`, `endpoint` and `self-signed` found no matching
issue or PR.

## Non-claims

Static code review at the pinned SHAs; no live discovery port was contacted.

## Security note

`SECURITY.md` asks for private vulnerability reporting; the owner asked for public
filing of this audit. This is a non-weaponised mechanism description.

---

## [#1564](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1564) — [P1] Peer connections table is unbounded; inbound handshake response registers unvalidated endpoints

**Priority:** P1 — High
**Category:** bug, security (suggested labels: `bug`, `security`)

**Refs audited:** `master` `3fe59ddf467b4fa86dd6f85878032674d0bc3a18`; `ca-release`
`f8553bcb8c646b8f2541386146e87b6d18dce375`; `ca-canary`
`b7294a208bdeef786ddf216c4f9dc4ebb0a4d5d5` (all cited files are byte-identical on the
three refs). rholo reference: `origin/dev` `54bcb4c041f63dd7fbd5042de56acbf610bf3f8d`.

## Summary

The connection table is an unbounded `Vec<Connection>` that is cloned on every add
(O(n²) work as it grows), and `ProtocolHandshakeResponse` registers the sender's
id/host/ports from the message header without any prior handshake state and without a
same-network or public-address check. A host with a self-signed P-256 certificate and
the network id can add entries at will; eviction runs only through heartbeat batches,
so addition outpaces it. Stored endpoints are later dialled for heartbeats, broadcasts
and streams.

## Mechanism (code evidence)

- `comm/src/rust/rp/connect.rs:218-300`: `Connections(pub Vec<Connection>)` has no
  maximum; `add_conns` (line 250) clones the whole existing list
  (`existing_without_duplicates`) and extends it (line 262). `flat_modify` also clones
  the list on each mutation (`connect.rs:347-360`).
- `comm/src/rust/rp/handle_messages.rs:135-142`: `handle_protocol_handshake_response`
  adds the peer unconditionally:
  `connections_cell.flat_modify(|connections| connections.add_conn_and_report(peer.clone()))`
  (line 140). No handshake state, no same-network-class check, no address validation.
- The only sender check is TLS-certificate id equality
  (`comm/src/rust/transport/ssl_session_server_interceptor.rs:150-200`); any host can
  generate a self-signed P-256 certificate whose derived address is its claimed id
  (`comm/src/rust/transport/hostname_trust_manager_factory.rs:287-315`). Handshake
  packets are control-plane (`type_id = None`), classified `Pull` and accepted with an
  empty chain id (`comm/src/rust/rp/chain_id.rs:26-34,110-145`).
- Eviction `clear_connections` (`connect.rs:381-490`) pings only `heartbeat-batch-size`
  peers per `cleanup-interval` (defaults 100 per 10 s, threshold 3,
  `defaults.conf:151,158`), bounding eviction near ~3.3 peers/s.
- `comm/src/rust/rp/connect.rs:525-590`: stored peers are dialled by
  `find_and_connect`, and heartbeats/broadcasts send to them.

## Impact and conditions

- Node exposing the protocol port (default `0.0.0.0`, default
  `network-id = "testnet"`, `defaults.conf:22`).
- Remote resource exhaustion (memory and O(n²) clone CPU) by adding many distinct
  identities; uncontrolled outbound dials to attacker-chosen `host:port` (SSRF/scan);
  churn and possible eviction of honest entries; compounding with #1378 and the
  Kademlia issue filed separately.

## Suggested direction

Cap the connection table and evict oldest entries (rholo
`comm/src/rp/connect.rs:20,40-56` `MAX_CONNECTIONS = 1024`); require handshake state and
validate endpoint host against the subnetwork class and resolved local/private ranges
(rholo `comm/src/rp/handle_messages.rs:97,153,242` `check_peer_on_same_network` and
`is_local_address_resolved`); rate-limit handshakes. Keep the authenticated-handshake
registration so a refused reply does not deadlock joins.

## Related existing issues

#1378 (`unreachable_peers` unbounded) and #1277 (closed, TLS handshake timeout
investigation) are adjacent. Searches for `connection table`, `handshake`, `endpoint`,
`MAX_CONNECTIONS`, `self-signed` and `connections table` found no matching issue or PR.

## Non-claims

Static code review at the pinned SHAs; no runtime connection flood was attempted.

## Security note

`SECURITY.md` asks for private vulnerability reporting; the owner asked for public
filing of this audit. No weaponised steps are included.

---

## [#1565](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1565) — [P1] Protocol 7: v6 validation updates the attestation tally before validation completes

**Priority:** P1 — High (escalates to P0 if a two-node reproduction confirms a
conflicting state-floor/LFB commit; see Impact)

**Category:** bug, cost-accounting (suggested labels: `bug`, `cost-accounting`)

**Refs audited:** `ca-release` `f8553bcb8c646b8f2541386146e87b6d18dce375` and
`ca-canary` `b7294a208bdeef786ddf216c4f9dc4ebb0a4d5d5` (the cited files are
byte-identical on both). `master` `3fe59ddf467b4fa86dd6f85878032674d0bc3a18` has no
`casper/src/rust/v6/` tree. rholo reference: `origin/dev`
`54bcb4c041f63dd7fbd5042de56acbf610bf3f8d`.

## Summary

On Protocol 7, `MultiParentCasperImpl::validate_contents` calls
`V6Engine::observe_block` immediately after the structural `check_block` succeeds, but
before `Validate::deploy_costs`, `compute_bonds`, neglected-equivocation and phlo-price
checks can still reject the block. `observe_block` inserts the block's attestation into
the engine's node-local `tally` and calls `observe_attestation`; nothing rolls those
back when a later check rejects the block. `V6Engine::state_floor` derives the
attested position from that node-local tally and `commit_state_floor` commits the LFB
without re-verifying the quorum from DAG content. Nodes that validate a rejected block
and nodes that never see it can therefore hold different attestation tallies for the
same DAG.

## Mechanism (code evidence)

- `casper/src/rust/engine/multi_parent_casper/validation_dispatcher.rs:375-377`:
  `engine.observe_block(block, &body)` runs right after `engine.check_block`.
- Later checks in the same function can still reject the block:
  `Validate::deploy_costs` (line 400), `compute_bonds` (line 464),
  `EquivocationDetector::check_neglected_equivocations` (line 471-480),
  `Validate::phlo_price` (line 487-505).
- A reachable invalid-but-structurally-valid block: `v6/validity.rs:87-96` accepts a
  deploy with negative `phlo_limit` (demand uses `phlo_limit.max(0)`), and
  `Validate::deploy_costs` then rejects it via
  `models/src/rust/casper/protocol/casper_message.rs:1654-1656`
  (`phlo_limit < 0`). Neglected equivocation is a second rejection path.
- `casper/src/rust/v6/engine.rs:437-450` (`observe_block`) calls
  `core.count(&block.sender, block.seq_num, attestation)` and
  `core.observe_attestation(...)`; `core.rs:385-393` keeps only the highest
  `seq_num` per sender and ignores equal `seq_num`. There is no removal path except
  process start (`rebuild_tally`, `engine.rs:554-583`, which scans heights above
  the last finalized block with `valid_only = false` and counts the available v6
  attestations; there is no canonical-chain filter). On restart the tally is
  rebuilt from whatever is stored: an input that was never stored does not
  return, while a block retained on a side branch is counted again.
- `casper/src/rust/v6/core.rs:395-425` (`attested_position`) computes the >2/3
  position from `self.tally`; `v6/engine.rs:589-630` (`state_floor`) calls it and
  `finalization_runner.rs:745-799` commits the result through `commit_lfb` with only
  main-chain/body-held checks.

## Impact

- A bonded validator can sign a structurally valid Protocol 7 block that passes
  `check_block` and `block_summary` but fails a later check (e.g. a deploy with
  negative `phlo_limit`). Peers that validate and reject it still record its
  attestation; peers that never receive it do not. Because equal `seq_num` is ignored,
  a real block at the same sequence cannot replace the poisoned entry; it persists
  until a higher-sequence block from that sender or a restart. The poisoned entry can
  point at an old executed block or at an unexecuted root, changing which stake counts
  toward the >2/3 attested position.
- The divergence matters most where honest stake alone is not strictly >2/3 (e.g. a
  three-equal-validator shard, or while another validator's latest attestation is not
  executed locally — the #1413 join/lag conditions). Nodes with the same DAG can then
  commit different state-floor/LFB candidates (different last-finalized-block and
  settlement basis), and a poisoned node can stall state-floor advancement until
  restart. If a two-node reproduction shows two nodes committing conflicting LFBs,
  this is P0 finality divergence.

## Suggested direction

Move attestation/tally observation and pending inclusion bookkeeping to the
`ValidBlock` admission path after every validation check passes (or roll back on
`Either::Left`/error). Derive the `state_floor` quorum from DAG-held attestations, or
reject candidates whose quorum is not in the DAG. Make `count` ignore attestations from
blocks not present and valid in the DAG. Add a regression test that validates a
structurally valid v6 block with a negative `phlo_limit` deploy and asserts tally and
`state_floor` are unchanged. rholo's typed state kernel models this boundary as
"raw wire values cross only a validated constructor" (Law 132b,
`spec/Rchain/Typed/State.lean`, `shared/src/typed/node.rs`) and keyed floor
derivation as a pure function of consensus-checked content (Laws 132–133).

## Related existing issues

#1413 (closed), #1486, #1497, #1538, #1541 and #1417 are adjacent but cover different
causes (speculation window, fault-tolerance API field, equivocation log during DAG
insert, DAG lock hold, conflicted-envelope settlement). Searches for
`observe_block tally`, `attestation tally`, `state floor invalid block`, `tally
validated block`, `observe_attestation` and `rebuild_tally` found no matching issue or
PR.

## Non-claims

Static code review at the pinned refs; no two-node reproduction was run. The
divergence conditions are inferred from the code path and the cited validation
ordering.

## Security note

This is a consensus/finality robustness finding, not an exploit recipe. `SECURITY.md`
prefers private reporting; the owner asked for public filing of this audit.

---

## [#1566](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1566) — [P1] Protocol 7: process-global unrun-envelope map in block_facts grows without bound

**Priority:** P1 — High
**Category:** bug, cost-accounting (suggested labels: `bug`, `cost-accounting`)

**Refs audited:** `ca-release` `f8553bcb8c646b8f2541386146e87b6d18dce375` and
`ca-canary` `b7294a208bdeef786ddf216c4f9dc4ebb0a4d5d5` (cited files are byte-identical
on both). `master` `3fe59ddf467b4fa86dd6f85878032674d0bc3a18` has no `v6/` tree.
rholo reference: `origin/dev` `54bcb4c041f63dd7fbd5042de56acbf610bf3f8d`.

## Summary

The Protocol 7 block-facts module keeps a process-global `UNRUN` map
(`HashMap<BlockHash, HashSet<Bytes>>`) alongside a 32 MiB-bounded facts cache. The
facts cache clears on overflow, but `UNRUN` has no bound, eviction or clear. It is
populated for every canonical v6 record that contains any `NotRun` or `Voided`
envelope, and again on every startup for all canonical records after the last
finalized block. On Protocol 7 shards that routinely refuse or void envelopes the map
grows monotonically with block count and survives block-store GC and history pruning.
A second consequence is that `block_facts.applied_sigs` depends on this process-local
map, so a restarted node can compute different facts for blocks at or below its LFB
than a peer that did not restart.

## Mechanism (code evidence)

- `casper/src/rust/finality/block_facts.rs:87-100`: `static UNRUN:
  OnceLock<Mutex<HashMap<BlockHash, HashSet<Bytes>>>>`; `set_unrun` inserts
  unconditionally when `sigs` is non-empty (lines 92-100). No remove/clear/capacity.
  Contrast the bounded `FactsCache` at `block_facts.rs:21,76-84` (32 MiB budget,
  clears on overflow).
- `casper/src/rust/v6/core.rs:893,960-968`: `register_unrun(&record)` after every
  `fix_marked`; it collects every envelope where `!ran || void_reason().is_some()`.
  Gate refusals (`AlreadyIncluded`, `InsufficientFunds`, `InvalidTerms`,
  `ForeignSignature`, `Overflow`, `Discarded`) and void blocks are routine sources
  (#1548, #1417 workloads).
- `casper/src/rust/v6/engine.rs:240-247` and `v6/core.rs:428-441`:
  `register_unrun_after(position)` re-inserts every canonical record after the LFB
  position at startup.
- `casper/src/rust/finality/block_facts.rs:135-147`: `applied_sigs` subtracts `UNRUN`
  only when the local process map holds the entry; the map is not persisted with the
  block.

## Impact

- Unbounded (slow) heap growth on Protocol 7 nodes, not bounded by block-store GC or
  history pruning; re-populated after restart.
- Restart-dependent block facts for blocks at/below the LFB: a restarted node can
  compute a different `applied_sigs` than a peer that never restarted, which feeds
  floor/containment queries.

## Suggested direction

Bound `UNRUN` to the same retained/speculation window that the executor record store
keeps and prune it with that window, or derive unrun sigs from the block record or
persisted metadata instead of a process-global map. Make block facts for old blocks
independent of process start position (persist the unrun set with the record, or
recompute it from the stored record).

## Related existing issues

#1063 and #1536 (heap growth/OOM) are measured on Protocol 1; #1419 is the Protocol 7
RSpace cold-store growth (fixed by #1487); #923 is closed generic disk growth. Searches
for `unrun`, `set_unrun`, `block_facts`, `v6 executor state` and `memory leak` found
no matching issue or PR.

## Non-claims

Static code review at the pinned refs; growth rate under normal load was not measured.

## Security note

Availability/robustness finding. `SECURITY.md` prefers private reporting; the owner
asked for public filing of this audit.

---

## [#1567](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1567) — [P1] ca-release/ca-canary lack the signing-record own-sequence guard; a restored validator can re-sign and be slashed

**Priority:** P1 — High (validator bond loss; escalation to P0 possible if it
shrinks the active set enough to stall finality)

**Category:** bug, security-adjacent recovery defect (suggested labels: `bug`)

**Refs audited:** `ca-release` `f8553bcb8c646b8f2541386146e87b6d18dce375`; `ca-canary`
`b7294a208bdeef786ddf216c4f9dc4ebb0a4d5d5`; `master`
`3fe59ddf467b4fa86dd6f85878032674d0bc3a18`. rholo reference: `origin/dev`
`54bcb4c041f63dd7fbd5042de56acbf610bf3f8d`.

## Summary

`master` keeps a durable record of the last block signed per chain
(`casper/src/rust/signing_record.rs`) and its proposer holds proposals while
the snapshot is behind that record (`#1372`, merged into `dev`/`master` as
`f9068320d`; closed issue #1062 reported it fixed there). That retained-record
guard is what refuses any block at or below the recorded sequence before
broadcast. `ca-release` and `ca-canary` do not contain `SigningRecord` and do
not have that guard: both proposer paths derive the next sequence number from
the local snapshot's `max_seq_nums`, so a validator restored from an LFS anchor
that predates its own last block can re-sign at a sequence it already used.

The retained-record guard and valid recovery onto a new line are separate
things. When the signing record is lost, the restore test
(`casper/tests/multi_node/restored_validator_sequence_spec.rs:810-845` on
`master`) asserts that a recovery block carries the same sequence number as
the block it replaces, that peers accept both blocks in either arrival order,
keep the recovery as the validator's latest and record no equivocation, and
that a recovery that does not hold is invalid rather than an equivocation. The
CA branch defect is the missing stop against signing at a sequence the
validator has already used; a conforming recovery is not itself a slashable
equivocation.

## Mechanism (code evidence)

- `ca-canary`/`ca-release` have no `casper/src/rust/signing_record.rs` (file
  absent) and no `signing_record_hold` / `record` call in the proposer.
  `git merge-base --is-ancestor f9068320d` is true for `origin/master` and false
  for `origin/ca-release` and `origin/ca-canary`.
- Protocol 7 proposer: `casper/src/rust/v6/engine.rs:818-822` derives
  `seq_num` from `snapshot.max_seq_nums.get(&self_key)` (`+ 1`, default 1).
- Protocol 1 proposer on the ca branches:
  `casper/src/rust/blocks/proposer/block_creator.rs:2953-2962` derives
  `next_seq_num` from `casper_snapshot.max_seq_nums` the same way.
- Master's guard: `casper/src/rust/signing_record.rs:135-162` (`record` refuses
  a block with `seq_num <= recorded.seq_num`, writes durably before broadcast);
  `casper/src/rust/blocks/proposer/proposer.rs:289-314` (`signing_record_hold`
  waits for recovery/quorum when the record lacks the key's block) and
  `proposer.rs:1079` (`self.signing_record.record(block)?` before the block is
  served). `#1062` was closed with a comment from a Protocol 7 `ca-canary`
  test build reproduction; the current `ca-canary`/`ca-release` still have the
  older derivation.

## Impact and conditions

- Any validator on a Protocol 7 release-train shard (LFS restore path) that
  restores from an anchor below its own latest finalized/unfinalized block and
  whose DAG view lacks that block. The restored validator derives a sequence
  number it previously signed and, with no retained-record guard and no
  recovery hold, proposes an ordinary block at that sequence; two blocks for
  the same sender/sequence can then exist (see #1538's concurrent-insert
  observation). On `master` the retained `SigningRecord` holds the proposer
  until recovery and refuses any block at or below the recorded sequence. A
  valid recovery onto a new line is accepted by peers without recording an
  equivocation (`restored_validator_sequence_spec`); the liability the missing
  guard creates is that a same-sequence block signed without a recovery is
  left to peer admission rules rather than refused at the proposer.
- This is a release-branch regression: the fix exists on `master`/`dev` but has
  not been ported to `ca-release`/`ca-canary`, and no open issue tracks the
  backport.

## Suggested direction

Port the master `SigningRecord` hold/record guard to `ca-canary` and
`ca-release` for both proposer paths: hold proposals while the snapshot is
behind the recorded sequence (or while recovery/quorum check is pending),
record the signed block durably before broadcast, and refuse any block whose
sequence is `<=` the recorded one. Wire the restore-time recovery hook
(`restore_needs_recovery` on master) or a minimal equivalent. Add regression
tests for Protocol 7 and Protocol 1 restore reusing a sequence. rholo states
the corresponding law as Law 122 (a validator never re-signs a sequence) plus
Laws 123–124 (announcement continuity) and 128 (recovery preserves accepted
work) — see `spec/LAWS.md`, `rholo` `casper` signing/sequence witnesses.

## Related existing issues

Closed #1062 (fixed in #1372 on dev/master) and #1246; this issue is the
release-branch backport gap. Searches for `signing record`, `restored validator
sequence`, `equivocate sequence ca-canary` found no open issue tracking the
missing guard on `ca-canary`/`ca-release`.

## Non-claims

Static code review at the pinned refs; no live restore/equivocation test was
run on the ca branches.

## Security note

Recovery-safety finding; `SECURITY.md` prefers private reporting, the owner
asked for public filing of this audit.

---

## [#1568](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1568) — [P1] LFS block-requester leg has no overall/no-progress deadline; restore can hang in Initializing forever

**Priority:** P1 — High
**Category:** bug (suggested labels: `bug`, `testnet-path`)

**Refs audited:** `master` `3fe59ddf467b4fa86dd6f85878032674d0bc3a18`; `ca-release`
`f8553bcb8c646b8f2541386146e87b6d18dce375`; `ca-canary`
`b7294a208bdeef786ddf216c4f9dc4ebb0a4d5d5`. rholo reference: `origin/dev`
`54bcb4c041f63dd7fbd5042de56acbf610bf3f8d`.

## Summary

The LFS restore has a 600-second no-progress deadline for the tuple-space and
horizon state streams, but the block-request leg has no overall or no-progress
deadline. `lfs_block_requester::stream` only doubles a resend timeout up to
128 seconds and resends forever. If a peer goes silent after the tuple-space
sync finishes, or a `BlockPrunedResponse` arrives for a key that `may_skip`
refuses, the block stream loops indefinitely. The node remains in
`Initializing`, `retry_restore` never runs, and only an external
timeout/restart (which repeats the state) exits.

## Mechanism (code evidence)

- `casper/src/rust/engine/lfs_block_requester.rs:28`: `LFS_MAX_REQUEST_TIMEOUT =
  128s`. `stream` (lines 672-681 on ca-canary; 785-794 on master) takes
  `request_timeout` only, no overall deadline. On idle it doubles
  `current_timeout` up to the cap and resends forever (lines 789-793 and
  869-909 on ca-canary; 913-914, 990-1027 on master).
- `casper/src/rust/engine/initializing.rs:1235-1259` (ca-canary; 1573-1599 on
  master): `LFS_SYNC_DEADLINE = 600s` is passed to
  `lfs_tuple_space_requester::stream` and to the horizon stream
  (`initializing.rs:1391-1399` ca-canary), but `lfs_block_requester::stream`
  receives only `lfs_request_timeout`. The block future is awaited in
  `tokio::try_join!(block_request_future, tuple_space_future)` at
  `initializing.rs:1303` (ca-canary; 1641 master) with no timer around the
  block leg.
- `lfs_block_requester.rs:218-240` (ca-canary; 235-258 master): `pruned()` only
  skips a key when `may_skip` is true (outside the window and final). For an
  in-window key or the first report, `pruned()` returns false and leaves the key
  `Requested`, so the resend loop continues.
- `retry_restore` runs only when `handle_approved_block` returns an `Err`
  (`initializing.rs:991-998` ca-canary); a silent block leg never returns.

## Impact and conditions

- A joiner or rejoining validator restoring from an LFS anchor whose block leg
  meets a silent/disconnected peer after the tuple-space sync completes, or a
  non-skippable pruned reply from the bootstrap, stalls permanently in
  `Initializing` with no typed error and no retry.
- Fixes #1471's bound-0 symptom but does not add a deadline; #1471's symptom
  can remain fatal for a key pruned inside the window.

## Suggested direction

Give `lfs_block_requester::stream` a bounded overall/no-progress deadline
(mirroring the tuple-space/horizon requesters, resetting on an accepted block)
and return a typed `CasperError` so `retry_restore` re-requests approved state
or fails loudly. Classify non-skippable pruned responses as a restore error
rather than silent resend. Add tests for a silent peer after state sync and a
pruned key inside the window. rholo's Laws 69 (page-walk give-up), 71 (window
bounds join progress), 94 (bounded exit) and 131a (no silent stoppage) state the
expected typed, bounded behaviour.

## Related existing issues

#1471 (Protocol 7 restore bound 0 and pruned resends — different root cause and
fixed on PR #1307 head), #1410 and #1539 (state-root waits) are related. Searches
for `LFS block requester deadline`, `block requester no progress`, `LFS restore
hang` and `deadline` found no matching open issue.

## Non-claims

Static code review at the pinned refs; no live LFS restore stall was reproduced.

## Security note

Liveness finding; `SECURITY.md` prefers private reporting, the owner asked for
public filing of this audit.

---

## [#1569](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1569) — [P1] Floor state containment and settled-rejection guard ignore persisted effects of failed-precharge deploys

**Priority:** P1 — High (P0 if a floor/LFB advances over such a state — committed
state loss class)

**Category:** bug (suggested labels: `bug`)

**Refs audited:** `master` `3fe59ddf467b4fa86dd6f85878032674d0bc3a18` (all cited
lines below are on master; the two ca refs carry the same runtime/merge code and
are noted where relevant). rholo reference: `origin/dev`
`54bcb4c041f63dd7fbd5042de56acbf610bf3f8d`.

## Summary

The finality and merge layers model a block's state effects as its non-failed
body deploys plus `body.applied_from_scope`. But a deploy whose precharge fails
is stored with `is_failed = true` while its precharge state effects (the event
log and mergeable-channel data) persist in the block's post-state and are not
reverted. `BlockIndex::new` then skips failed deploys, which is the trigger
observed in open issue #1427 (a vault handler created during failed precharge is
dropped across a DAG merge). This issue tracks a separate consequence: the
finality containment check and the settled-rejection tripwire are blind to
those persisted effects, so a floor candidate or merge missing a finalized
failed-precharge effect is still accepted as containing the floor.

## Mechanism (code evidence)

- `casper/src/rust/rholang/runtime.rs:628-650` (master): on precharge
  `Either::Left(error)`, `empty_pd.is_failed = true` is set, the accumulated
  `event_log` and `mergeable_channels_data` are returned, and precharge state is
  not reverted.
- `casper/src/rust/merging/block_index.rs:142,201` (master): failed user and
  failed system deploys are skipped from `BlockIndex`, so the merge state diff
  has no chain for the failed deploy's effects.
- `casper/src/rust/finality/block_facts.rs:120-127` (master): `applied_sigs` is
  built from non-failed deploys plus `applied_from_scope`.
- `casper/src/rust/finality/floor.rs:190-217,283-340` (master):
  `introduced_sigs_metered` ignores failed deploys; `state_contains_metered`
  compares only those sig sets.
- `casper/src/rust/finality/deploy_lifecycle.rs:105-125,226` (master):
  `effect_in_state_of` / settled probes use the same fact set.
- `casper/src/rust/util/rholang/interpreter_util.rs:2259-2285` (master):
  `assert_no_settled_rejection` relies on `effect_in_state_of`; it cannot fire
  for a failed-precharge effect.

## Impact

- A floor candidate whose state omits a failed-precharge effect present in a
  finalized block can be judged to contain the floor, and a merge that rejects
  or drops such a chain does not trip the settled-rejection safeguard.
- Together with #1427's merge drop this can let the LFB/floor advance away from
  committed state without refusal; the creator deploy is also recorded as
  failed while its state artifact exists and can be funded, so settlement and
  state accounting disagree.

## Suggested direction

Either stop persisting precharge state effects on failure (make `is_failed`
state-neutral so the invariant holds), or include persisted failed-deploy
effects in `BlockFacts`/floor state facts (e.g. record the affected channels
from the failed deploy's event log/state diff). Add a regression where a
finalized failed-precharge vault handler cannot be omitted by floor containment
or a merge without a named refusal. rholo Law 133a requires a deterministic
merge with every rejected chain in a reason-carrying ledger and no silent drop;
`shared/src/typed/merge.rs` (`resolve_layer`, `Rejected` with a non-empty reason)
and `shared/src/typed/settlement.rs` are the typed counterparts.

## Related existing issues

#1427 (open; the merge trigger and vault-handler observation; this containment
blind spot is not covered there), closed #873 and #950 (same family). Searches
for `state_contains`, `state_containment`, `settled rejection`, `failed precharge
state` and `finalized-floor safety violation` found no open issue for the
containment/settled-guard blind spot.

## Non-claims

Code-level confirmation at the pinned refs; an end-to-end floor-advance
reproduction was not run.

## Security note

Consensus/finality robustness finding; `SECURITY.md` prefers private reporting,
the owner asked for public filing of this audit.

---

## [#1570](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1570) — [P0] Privileged gRPC/admin APIs bind 0.0.0.0 and are unauthenticated; api-server.host is ignored by both gRPC servers

**Priority:** P0 — Critical (unauthenticated privileged API exposure and remote
root-path resource exhaustion)
**Category:** bug, security (suggested labels: `bug`, `security`)

**Refs audited:** `master` `3fe59ddf467b4fa86dd6f85878032674d0bc3a18`; `ca-release`
`f8553bcb8c646b8f2541386146e87b6d18dce375`; `ca-canary`
`b7294a208bdeef786ddf216c4f9dc4ebb0a4d5d5` (the cited gRPC/repl/routes code is
identical on all three). rholo reference: `origin/dev`
`54bcb4c041f63dd7fbd5042de56acbf610bf3f8d`.

## Summary

Both gRPC servers ignore `api-server.host` and bind `0.0.0.0`. The internal gRPC
port (default 40402) serves the REPL (`Repl.run`/`Repl.eval`), Propose, LSP,
Deploy and gRPC reflection with no authentication. `Repl.eval` executes arbitrary
Rholang in the node process with `Cost::unsafe_max()` (no phlo bound) and no
caller-level concurrency or rate limit. The documentation in `defaults.conf`
says `host = 127.0.0.1` restricts access to the API servers and that the
internal port "should NOT be exposed externally"; the gRPC path does not honour
either instruction, and the shipped docker and Helm manifests publish 40402 and
40405. The admin HTTP router also has wildcard CORS and no Origin guard.

## Mechanism (code evidence)

- `shared/src/rust/grpc/grpc_server.rs:93,122`: both `start_with_service` and
  `start_with_router` build `([0, 0, 0, 0], self.port)`; `GrpcServer::new(port)`
  takes no host.
- `node/src/rust/runtime/servers_instances.rs:214,244`:
  `GrpcServer::new(port_grpc_external)` and `GrpcServer::new(port_grpc_internal)`.
  `api_server.host` is used only for the HTTP/admin HTTP listeners
  (`servers_instances.rs:277,310`).
- `node/src/main/resources/defaults.conf:176-190`: `host = "0.0.0.0"` with the
  comment "Bind address for all API servers (gRPC + HTTP)"; internal gRPC
  "Should NOT be exposed externally; bind via `host = 127.0.0.1` or firewall".
- `node/src/rust/api/grpc_package.rs:141-160,184-233`: `configure_server` has
  no authentication layer (its `request_timeout` defaults to 1 hour,
  `defaults.conf:290`); `acquire_internal_server` registers `ReplServer`,
  `LspServer`, `DeployServiceServer`, `ProposeServiceServer` and reflection.
- `node/src/rust/api/repl_grpc_service.rs:39-69`: `execute_code` evaluates with
  `Cost::unsafe_max()` (`rholang/src/rust/interpreter/accounting/costs.rs:77`,
  `i64::MAX`) with no timeout or rate limit; `Repl.run`/`Repl.eval` expose it
  (`repl_grpc_service.rs:100-130`).
- `node/src/rust/web/routes.rs:68-84` and
  `node/src/rust/web/admin_web_api_routes.rs:14-33`: admin router has
  `CorsLayer::new().allow_origin(Any)` and `/api/propose` has no auth/origin
  check.
- Shipped manifests publish the privileged ports, e.g. `docker/shard.yml:95,98`
  (40402, 40405; also per-validator mappings at 141-143, 176-178, 211-213,
  292-295), `docker/observer.yml:46,49`, `docker/standalone.yml:38,40`,
  `docker/helm/f1r3fly/values.yaml:113,119,125`.

## Impact and conditions

- Any host that can reach the API ports (default bind `0.0.0.0`, and the shard
  and Helm manifests publish them) can call REPL, Propose, LSP and Deploy
  without authentication. An operator who follows the config comment and sets
  `host = 127.0.0.1` still exposes both gRPC servers on all interfaces.
- A REPL request evaluates attacker-chosen Rholang with an effectively
  unlimited phlo budget in the node process; unbounded work can consume
  CPU/memory until OOM-kill or starve consensus workers. The 1-hour request
  timeout does not bound work that finishes or spawns before it.
- `/api/propose` can be triggered by a browser page visiting the operator's
  machine because the admin router sets wildcard CORS and has no Origin guard.

## Suggested direction

Give `GrpcServer` / `servers_instances` a bind address from `api-server.host`
(or separate gRPC/admin bind settings) and bind both external and internal gRPC
to it; default the internal gRPC/REPL surface to loopback or a Unix socket;
reject non-loopback requests on internal services or require authentication;
remove the wildcard CORS and add an Origin guard on the admin router; bound or
disable REPL in production builds; update the docker/Helm manifests not to
publish 40402/40405 by default. Add a regression test that sets
`host = 127.0.0.1` and asserts both gRPC listeners are loopback-only. rholo's
counterparts: loopback-bound admin with `admin_origin_guard`
(`node/src/web/http.rs:3557-3625` at rholo `54bcb4c`) and typed node health.

## Related existing issues

Searches for `admin API`, `port-grpc-internal`, `ReplService`, `0.0.0.0`,
`host ignored`, `bind address`, `api-server.host` and `127.0.0.1` found no
matching open issue (closest closed: #1329, #1365, #909).

## Non-claims

Static code review at the pinned refs; no live network probe or REPL call was
made.

## Security note

`SECURITY.md` asks for private vulnerability reporting; the owner explicitly
asked for public filing of this audit. Mechanism, conditions and fix direction
only — no exploit payload.

---

## [#1571](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1571) — [P1] Protocol 7: exploratoryDeploy and other non-v6 runtimes run with seal_records off, disagreeing with chain execution

**Priority:** P1 — High
**Category:** bug, cost-accounting (suggested labels: `bug`, `cost-accounting`)

**Refs audited:** `ca-release` `f8553bcb8c646b8f2541386146e87b6d18dce375` and
`ca-canary` `b7294a208bdeef786ddf216c4f9dc4ebb0a4d5d5` (cited files are identical);
`master` `3fe59ddf467b4fa86dd6f85878032674d0bc3a18` has no seal-record feature.
rholo reference: `origin/dev` `54bcb4c041f63dd7fbd5042de56acbf610bf3f8d`.

## Summary

On Protocol 7 shards, block execution (play and replay) always runs with
`seal_records = true`, but `exploratoryDeploy` and other runtimes created
through `RuntimeManager::spawn_runtime` without `SystemGate` run with the default
`seal_records = false`. `seal_records` is not instrumentation: it gates stored
seal records, continuation seals, deployment-seal checks, wallet authority and
signer selection, and seal protos change serialized data/continuation bytes.
Exploratory previews therefore execute Protocol 7 terms under legacy (pre-seal)
rules, returning answers, payers and costs that differ from on-chain execution.

## Mechanism (code evidence)

- `rholang/src/rust/interpreter/rho_runtime.rs:1670` creates every runtime with
  `seal_records = Arc::new(AtomicBool::new(false))`, shared into the reducer at
  line 1718; setter/getter at lines 434-451.
- Protocol 7 block execution sets it true: `casper/src/rust/v6/executor.rs:263`
  (play), `:336` (replay), and `SystemGate::apply` at
  `casper/src/rust/util/rholang/runtime_manager.rs:275-276` (close/system).
- `RuntimeManager::play_exploratory_deploy` (`runtime_manager.rs:1427-1445`)
  calls `spawn_runtime` and `play_exploratory_deploy_with_phlo_limit`
  (`casper/src/rust/rholang/runtime.rs:1197-1244`); no `set_seal_records(true)`
  call exists on that path. The only production callers of
  `set_seal_records(true)` are the v6 executor lines above and `SystemGate`.
- The same default applies to `play_exploratory_par*` query runtimes
  (`runtime.rs:1247-1340`) and to `replay_compute_state`/`compute_state` when
  called without a `SystemGate` (`runtime_manager.rs:849,1116`).
- `seals_recorded()` (`rholang/src/rust/interpreter/reduce.rs:1779`) gates
  `stored_seal` (1781-1790), `continuation_seal` (1789-1810),
  `deployment_record` (1824-1840), `region_signers` (1842-1858), `stack_writer`
  (1860-1873) and the deployment-seal check (2075). `wallet_authority`
  (`rholang/src/rust/interpreter/system_processes.rs:1211-1227`) differs when
  records are on. Seal protos are part of `TaggedContinuation`/data hashing and
  serialization (`models/src/lib.rs:256-268,321-334`).
- Repository test showing the semantic difference on the same call:
  `rholang/tests/seal_wiring_spec.rs:354-377`
  (`code_with_no_record_draws_on_no_wallet_under_seal_records`): with
  `set_seal_records(true)` the call is refused and no wallet is charged; with
  `false` it succeeds and charges the deployer.

## Impact

- Wrong API answers and costs for clients using `exploratoryDeploy` (and other
  exploratory/query paths) on Protocol 7 shards: a call that on-chain execution
  refuses under seal authority succeeds in preview, and the reported payer/cost
  can differ. This also affects workflows such as #1373 where
  `exploratoryDeploy` is used to preview a signed deploy.
- A second, independent contributor to Protocol 7 approved-state restore
  mismatches: the ungated replay paths replay v6 blocks with
  `seal_records = false` (related to #1410 and the open PR #1307). No direct
  split among v6 executing nodes (both v6 play and replay set it true), hence
  P1 rather than P0.

## Suggested direction

Derive seal-record semantics from the active protocol/phase at runtime
construction (one protocol witness, not a post-construction atomic setter), and
pass the same value to exploratory, query, restore and replay runtimes. Make
`set_seal_records` private/test-only or replace it with the protocol
constructor. The API runs a synthetic deploy and returns the data, the queried
block and the cost (`node/src/rust/api/deploy_grpc_service_v1.rs:1047-1070` @
ca-canary);
it exposes neither the simulated post-state root nor a payer. Assert those
public response fields at the API boundary, and compare seal behaviour
internally using the same signer, pre-state and deploy inputs before unrelated
block effects (`casper/src/rust/rholang/runtime.rs:1197-1240,1414-1437` @
ca-canary). rholo's typed phase state (Law 132a; `spec/Rchain/Typed/State.lean`)
and Law 51 (Split: semantics selected by a runtime flag rather than the active
protocol) are the corresponding rules.

## Related existing issues

#1452 and #1540 (protocol-selected guard/seal semantics; same root class,
different consequence), #1373 (exploratoryDeploy vs signed deploy), #1410 and
the open PR #1307 (restore replay). Searches for `seal records`, `exploratory
seal`, `exploratoryDeploy seal records` found no open issue for the exploratory
API divergence.

## Non-claims

Static code review at the pinned refs; no live Protocol 7 node was queried.

## Security note

`SECURITY.md` prefers private reporting; the owner asked for public filing.

---

## [#1572](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1572) — [P1] Match-case guard evaluation is uncharged and clones bound values per reference

**Priority:** P1 — High (uncharged work / liveness risk; a reviewer may class
this P2 if the bounded depth is considered sufficient)
**Category:** bug, cost-accounting (suggested labels: `bug`, `cost-accounting`)

**Refs audited:** `master` `3fe59ddf467b4fa86dd6f85878032674d0bc3a18`; `ca-release`
`f8553bcb8c646b8f2541386146e87b6d18dce375`; `ca-canary`
`b7294a208bdeef786ddf216c4f9dc4ebb0a4d5d5` (same code path on all three).
rholo reference: `origin/dev` `54bcb4c041f63dd7fbd5042de56acbf610bf3f8d`.

## Summary

`eval_match` charges only the constant `match_eval_cost()` and the spatial match
steps. The `where` guard of a match case is then evaluated by `rho_pure_eval`
with no charge, meter or budget. Inside `rho_pure_eval` each variable reference
deep-clones its bound value. A small deploy can therefore match a large stored
value and evaluate a guard with many references to it at O(references ×
value_size) CPU and memory cost while paying only O(source length) parsing phlo
and constant match cost. Receive guards are charged through the RSpace search
price (legacy) or free under the recorded Protocol 7 interim; the match-case
path has no charge on any protocol.

## Mechanism (code evidence)

- `rholang/src/rust/interpreter/reduce.rs:1363` (master; 1520 ca-release/ca-canary):
  `self.cost.charge(match_eval_cost())?` once per match; `charged_match` charges
  `match_steps_cost`.
- `reduce.rs:1387-1391` (master; 1544-1548 ca): the case guard is evaluated with
  `rho_pure_eval::eval(g, &case_env)`; no meter, cost or budget is passed.
- `rho-pure-eval/src/eval.rs:240-246` (`resolve_var`) resolves bindings through
  `Env::get`; `rho-pure-eval/src/env.rs:49-56` returns `.cloned()`, so every
  `EVar` reference deep-clones the bound `Par`. Ground/collection evaluation
  clones again.
- The reducer's own variable read charges `var_eval_cost(&value)` =
  `10 + copy_cost(encoded_len)` (`reduce.rs:1308-1314` master; `1465-1471` ca;
  `rholang/src/rust/interpreter/accounting/costs.rs:358-360`), whereas the guard
  evaluator does not.
- Parsing cost is linear in source length (`costs.rs:334`), and the AST-depth
  limit (128) bounds nesting but not the number of guard references; repeated
  match sites or a contract loop multiply the work. On the integration branch
  the `CaseGuard` meter is also a no-op (not on pinned refs).

## Impact

- A cheap deploy can force far more CPU/memory work than its phlo pays (for
  example a guard with N references to a large bound or stored value), stalling
  a proposer and every replaying validator. Play and replay perform the same
  uncharged work, so there is no consensus split, but the phlo cap is bypassed
  and liveness is at risk. This is the same class as closed #1090/#1050.
- Note: this is related to but not the same as #1450 (static cost estimate for
  guarded receives) or #1540 (typed guard decisions and silent failures); neither
  names the match-case guard evaluation path.

## Suggested direction

Charge guard evaluation through the same cost schedule/meter as the reducer's
expression evaluator: charge variable copies, equality and operators (at the
existing `var_eval_cost` / `equality_check_cost` rates) and fail the deploy with
`OutOfPhlogistons` before unbounded work, or at minimum meter and bound
`rho_pure_eval` per call and price guards in `match_eval_cost`. A single total
guard decision with a budget (as #1540 proposes) would cover receive and
match-case sites. Add a regression test comparing guard work charges for
receive and match guards. rholo Law 132a (every non-advancing outcome names a
reason) and Law 91 (cost model) are the reference discipline.

## Related existing issues

#1540, #1450, #1518, #1459 and closed #1050/#1090 are adjacent. Searches for
`match guard cost`, `uncharged guard`, `guard budget`, `guard metering` and
`guard phlo` found no open issue naming uncharged match-case guard evaluation.

## Non-claims

Static code review at the pinned refs; no gas-benchmark or live deploy was run.

## Security note

Availability/cost-accounting finding; `SECURITY.md` prefers private reporting.

---

## [#1573](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1573) — [P1] ca-release/ca-canary lack the deferred-value state-export fix; an oversized state value makes LFS/horizon sync unfinishable

**Priority:** P1 — High
**Category:** bug, cost-accounting (suggested labels: `bug`, `testnet-path`)

**Refs audited:** `ca-release` `f8553bcb8c646b8f2541386146e87b6d18dce375`; `ca-canary`
`b7294a208bdeef786ddf216c4f9dc4ebb0a4d5d5`; `master`
`3fe59ddf467b4fa86dd6f85878032674d0bc3a18`. rholo reference: `origin/dev`
`54bcb4c041f63dd7fbd5042de56acbf610bf3f8d`.

## Summary

`master` fixed oversized state-export pages in #1506 (`445afcbd6` and
`773b0aeb4`, merged 2026-12-24/28): a data value or trie node larger than a page
or stream limit is now sent in parts (`acceptsDeferred`/`valuePart`). Neither
commit is an ancestor of `ca-release` or `ca-canary`. On the CA branches the
state-export proto has no deferred-value mechanism and the page builder cannot
bound a page below one trie node plus its data values. A state value or node
larger than the joiner's stream message limit makes every copy of the page
exceed the limit; the joiner drops each copy and the LFS/horizon sync cannot
finish.

## Mechanism (code evidence)

- `git merge-base --is-ancestor` is true for `origin/master` and false for
  `origin/ca-release` and `origin/ca-canary` for both `445afcbd6` and
  `773b0aeb4`.
- CA branches: `models/src/main/protobuf/CasperMessage.proto:596-616`
  (ca-canary) carries only `startPath`, `skip`, `take`, `maxBytes` in the
  state-export request/response — no `acceptsDeferred`/`valuePart` fields (grep
  for `accepts_deferred|value_part|defer_large_values|get_value_part` in
  `rspace++/src` and `casper/src/rust` finds nothing). `casper/src/rust/engine/deferred_values.rs`
  is absent.
- CA responder: `casper/src/rust/engine/running.rs:1255-1270` (ca-canary) uses
  `get_history_and_data_within` and returns history + data inline. The page
  builder keeps the first trie node unconditionally when node plus leaves exceed
  `maxBytes` (`rspace++/src/rspace/history/radix_tree.rs:643-646` on both CA
  refs).
- Master has the fix: proto fields at
  `models/src/main/protobuf/CasperMessage.proto:740-752`; deferred exporter at
  `casper/src/rust/engine/deferred_values.rs`; importer/export changes at
  `rspace++/src/rspace/state/rspace_importer.rs:141-279` and
  `rspace++/src/rspace/state/exporters/rspace_exporter_items.rs:113-166`.
- Reachability: closed #1503 recorded 236/236 pages refused at a 32 KiB joiner
  link with the pre-fix code and notes "the export code is the same on
  `ca-canary`". On Protocol 7 the growing wallet leaf (#1419) and any channel
  accumulating many datum/continuation items are paths to a large value;
  #1487 on ca-canary reduces new-genesis wallet growth but does not remove the
  unbounded-value class, and ca-release lacks #1487 as well.

## Impact

- A node cannot join or restore through LFS/horizon state sync from any state
  holding a value or node larger than the joiner's stream limit; each page copy
  is dropped and the joiner resends until its no-progress deadline. There is no
  workaround on the joining node except raising `max-stream-message-size` on
  both sides or a re-genesis.

## Suggested direction

Backport/merge #1506 (`445afcbd6`, `773b0aeb4`) to `ca-release` and `ca-canary`,
keeping the wire fallback for old peers. Port the #1506 tests
(`state_with_one_large_value`, `state_with_one_large_node`) to the CA branches,
plus a CA test using the deployment/default stream limit. Coordinate with the
open PR #1474 (the #1335 fix changes the same export/validation page contract)
and the 60-hour CA soak gate before promotion. State-export completeness is
rholo Law 70 (import soundness) and Law 101 (verified answers), where a value is
served only as bytes that hash to their key.

## Related existing issues

Closed #1503 (fixed on master only), open #1419 (growing Protocol 7 wallet
value), open #1335 (page-without-history-node leaf loss). Searches for
`state page stream limit`, `deferred value`, `acceptsDeferred`, `oversized state
page` found no open issue for the CA-branch backport gap.

## Non-claims

Static code review at the pinned refs; no CA-branch sync was run. The failure
mechanism is the one recorded in closed #1503 for the same pre-fix code.

## Security note

Availability finding; `SECURITY.md` prefers private reporting.

---

## [#1574](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1574) — [P1] max-number-of-parents is a node-local config value used in consensus validity (InvalidParents)

**Priority:** P1 — High
**Category:** bug (suggested labels: `bug`, `testnet-path`)

**Refs audited:** `master` `3fe59ddf467b4fa86dd6f85878032674d0bc3a18`; `ca-release`
`f8553bcb8c646b8f2541386146e87b6d18dce375`; `ca-canary`
`b7294a208bdeef786ddf216c4f9dc4ebb0a4d5d5`. rholo reference: `origin/dev`
`54bcb4c041f63dd7fbd5042de56acbf610bf3f8d`.

## Summary

`max-number-of-parents` is a node-local configuration value that feeds a consensus
validity predicate. `Validate::parents` returns `InvalidParents` when a block
has more parents than the local `max_number_of_parents`, and the validation
dispatcher passes `casper_shard_conf.max_number_of_parents` (loaded from config)
straight into validation. Unlike `max-parent-depth`, `deploy-lifespan`,
`min-phlo-price`, `epoch-length` and `max-phlo-limit`, it is not adopted from
on-chain state. The repository's own doctrine elsewhere requires consensus
parameters to come from chain state and refuse local fallback because "a node
running its own copies would accept blocks its peers reject (and vice versa)".
The repository's design doc `docs/designs/shard-parameter-governance.md`
already records this hazard.

## Mechanism (code evidence)

- `casper/src/rust/validate.rs:1604-1645` (`Validate::parents`): if
  `max_number_of_parents != UNLIMITED_PARENTS` and `parent_hashes.len() >
  max_number_of_parents as usize`, returns
  `BlockError::Invalid(InvalidBlock::InvalidParents)`.
- `casper/src/rust/engine/multi_parent_casper/validation_dispatcher.rs:346-366`
  passes `this.casper_shard_conf.max_number_of_parents` into
  `Validate::block_summary`.
- `casper/src/rust/casper_conf.rs:29-30` (`max_number_of_parents` serde config
  field); `node/src/main/resources/defaults.conf:470` sets `max-number-of-parents
  = 100` with the comment "Recommended: 3x shard size".
- `casper/src/rust/util/token_metadata_check.rs:125-147` documents and enforces
  the rule that validity values must not fall back to local configuration;
  `casper/src/rust/casper.rs:394-426` (`adopt_on_chain_consensus_parameters`)
  adopts six other consensus parameters from chain state but not
  `max_number_of_parents`.
- `docs/designs/shard-parameter-governance.md:73,109-120` records the same gap
  (the values "do not come from the chain"; validators with different values can
  reach different verdicts for the same block) and lists `shard-name` and
  standalone `disable_validator_progress_check` alongside it.

## Impact

- Two nodes with the same shard, protocol and state but different
  `max-number-of-parents` (or a standalone node with the progress check
  disabled) reach different validity verdicts for the same block. A node with a
  lower cap rejects blocks the rest of the set finalizes — its own proposals are
  refused and its observers diverge — which is a node-local configuration
  selecting consensus validity (rholo Law 51 `Split` class). The default is 100
  (recommended 3× shard size), so a mismatch requires operator misconfiguration
  or a shard size above the default; this is P1 rather than P0 because aligned
  defaults agree.

## Suggested direction

Make `max-number-of-parents` an on-chain/governed value read from the shard
parameter register and hard-fail like `getConsensusParameters`/`getFaultToleranceThresholdPpm`;
if a local setting remains, validate at startup that it equals the chain value
and refuse to run on mismatch. Restrict `disable_validator_progress_check` to
single-validator genesis configurations. Apply the same treatment to
`shard-name` if it is validity input. rholo Laws 51 (Split/Historic) and 54
(predicates read the current view, not local copies) are the corresponding
rules; the rholo register treats validity as a function of the consensus view.

## Related existing issues

#1511 and #765 (upgrade/fork requirements); the design doc TASK-025-9 records
the hazard. Searches for `max_number_of_parents`, `max-number-of-parents`,
`invalid parents config` found no open issue tracking this. If maintainers
consider the design draft's tracking sufficient, close this as a duplicate of
that work.

## Non-claims

Static code review at the pinned refs; no two-node misconfiguration test was
run.

## Security note

Consensus-configuration finding; `SECURITY.md` prefers private reporting.

---

## [#1575](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1575) — [P1] Deploy ingress has no default concurrency/rate/term-byte bound and parses before pool limits

**Priority:** P1 — High (if the node's public deploy API is expected to defend
itself; the design doc delegates adaptive submission to the external deploy
queue, in which case this is P2 hardening)
**Category:** bug, security (suggested labels: `bug`, `testnet-path`)

**Refs audited:** `master` `3fe59ddf467b4fa86dd6f85878032674d0bc3a18`; `ca-release`
`f8553bcb8c646b8f2541386146e87b6d18dce375`; `ca-canary`
`b7294a208bdeef786ddf216c4f9dc4ebb0a4d5d5` (the cited paths are the same on all
three). rholo reference: `origin/dev` `54bcb4c041f63dd7fbd5042de56acbf610bf3f8d`.

## Summary

The node-side deploy ingress has no default concurrency, rate or term-byte
bound. `api-server.deploy-max-inflight` defaults to `None`; HTTP bodies up to
16 MiB are JSON-decoded, signature-verified and Rholang-parsed before the deploy
pool's record/byte limits can refuse them; request handlers offload work to
blocking tasks without an aggregate cap. The defaults bind `0.0.0.0` and
publish 40401/40403. The design doc `docs/designs/deploy-admission.md` delegates
adaptive submission control to the external deploy queue, but that leaves
default deployments with no node-side defence when the API is exposed directly.

## Mechanism (code evidence)

- `node/src/main/resources/defaults.conf:179,208-209`: `host = "0.0.0.0"`,
  `http-max-body-bytes = 16M`, and no default `deploy-max-inflight` value.
- `node/src/rust/configuration/model.rs:185`: `deploy_max_inflight: Option<usize>`;
  `node/src/rust/api/mod.rs:15-75`: `DeployRequestLimiter` holds no semaphore
  when `None` (`is_limited()` false; acquisition is a no-op).
- `node/src/rust/web/shared_handlers.rs:318-341` (`DeployJson`): acquires a
  permit (a no-op when disabled) then parses `Json<DeployRequest>` up to 16 MiB;
  `deploy_handler` offloads every request with `spawn_blocking` (`:796-818`).
- `casper/src/rust/engine/multi_parent_casper/block_admission.rs:82,145-192`:
  `mk_term` parses the term before `reserve_deploy` checks pool limits, so a
  full pool still pays verification and parsing for every request. The gRPC
  path has the same opt-in limiter.
- rholo bounds the same surface: HTTP deploy rate, term-byte budget and
  optional in-flight caps with 429 + `Retry-After`
  (`docs/src/node/admission.md:13-36,52-66`; `node/src/web/http.rs:247-268,1264-1295`;
  `casper/src/pool.rs:46,168-205` at rholo `54bcb4c`).

## Impact

- An unauthenticated remote client can open many concurrent connections and
  submit signed deploys (up to 16 MiB each) or repeat valid requests; each is
  decoded, signature-verified and parsed before pool refusal, with no aggregate
  cap on blocking tasks. Under sustained load this can exhaust CPU/memory,
  starve consensus, or OOM the node. This is separate from #1106 (calibrating
  the 512-record/16 MiB pool limits), which does not add an ingress bound.

## Suggested direction

Choose a safe default for `api-server.deploy-max-inflight` (or turn the limiter
on by default with a documented value), add per-peer/per-deployer request and
term-byte rate limits (as rholo does), and apply size/format guards before
signature verification and parsing. Where safe, move pool-limit pre-checks
before `mk_term`. Document that operator-exposed 40401/40403 must be fronted by
the deploy queue or a limiter, and add a load test asserting bounded concurrent
parse work with 429/503 under flood. rholo's admission pool (Law 86: bounded
queue, no silent loss, safe refusal visible) is the reference.

## Related existing issues

#1106 (pool limit calibration) and closed #244/#710 are adjacent; the design
doc `docs/designs/deploy-admission.md:5-13,56-63` records the delegation choice.
Searches for `inflight`, `concurrency limit deploy`, `deploy admission`,
`rate limit`, `deploy flood` and `DoS` found no open issue for the ingress
bound.

## Non-claims

Static code review at the pinned refs; no load test was run. Maintainers may
treat the external deploy queue as the intended admission boundary; in that
case this is a documentation/default hardening item.

## Security note

Availability finding; `SECURITY.md` prefers private reporting.
