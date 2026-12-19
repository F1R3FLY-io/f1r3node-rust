# WebSocket Event Streaming

The node streams real-time events to clients via the `/ws/events` WebSocket endpoint.

## Connection

```
ws://<host>:<http-port>/ws/events
```

On connect, the server sends:
1. A `started` handshake: `{"event": "started", "schema-version": 1}`
2. Buffered startup events (replayed from the startup buffer)
3. Live events as they occur

Startup events that fired before the client connected are replayed from an in-memory buffer. The buffer is sealed when the node reaches Running state, after which only live events are streamed.

## Event Types

All events use the envelope format:

```json
{
  "event": "<event-type>",
  "schema-version": 1,
  "payload": { ... }
}
```

### Block Lifecycle

These fire continuously as the node processes blocks.

| Event | Description | Payload |
|-------|-------------|---------|
| `block-created` | Block proposed by this validator (before validation) | block-hash, block-number, timestamp, parent-hashes, justification-hashes, deploys, creator, seq-num, deploy-admission |
| `block-added` | Block validated and added to DAG | Same as block-created, without deploy-admission |
| `block-finalised` | Block finalized by consensus | Same as block-added |
| `transfers-available` | Transfer data extracted after finalization (readonly only) | block-hash, block-number, deploys (with transfers) |

The `deploys` array in block events contains objects with `id`, `cost`, `deployer`, `errored`, and optionally `transfers` (omitted on `block-created` and `block-added`, as transfer extraction has not yet occurred).

`deploy-admission` on `block-created` says how the block creator took fresh user deploys, and is `null` for a block built without selecting user deploys:

| Field | Description |
|-------|-------------|
| `cap` | The most fresh user deploys the block could take |
| `cap-hit` | Fresh deploys stayed in the pool because the block reached `cap` |
| `byte-cap-hit` | Fresh deploys stayed in the pool because the block reached its byte budget |
| `cap-source` | What set the cap: `normal`, `base`, `backlog`, `soft-backlog`, `soft-stalled`, `stale` or `hard` |
| `backpressure` | The cap was lowered because finality trails the tip or has stalled |
| `finality-lag` | Heights between the tip and the last finalized block when the block was created |

On a protocol 7 shard, the block creator fills `deploy-admission` as follows:

- `cap` is the number of envelopes that the block selected when a limit left an eligible envelope out. Otherwise it is the envelope limit of the shard. The count is taken before inclusion screening.
- `cap-hit` is `true` when the envelope limit or the block demand cap left an eligible envelope out. A deploy whose phlo limit alone is above the demand cap is not eligible.
- `byte-cap-hit` and `backpressure` are always `false`, and `cap-source` is always `normal`.
- When the execution-lag gate stops envelope selection, `deploy-admission` is `null`.

### Transfer Extraction Flow

Transfer data is not available at block creation or addition time — it requires block replay via the ReportStore. The node handles this asynchronously:

1. `block-finalised` fires immediately with deploy metadata (no transfers)
2. A background task replays the block via `BlockReportAPI` (or hits cache if already warm)
3. `transfers-available` fires with per-deploy transfer data

Each `amount` is the exact transfer amount in dust as a decimal string. See [64-bit integers and token amounts](api-reference.md#64-bit-integers-and-token-amounts).

On validator nodes, `transfers-available` is never emitted (block replay requires readonly mode).

On a protocol 7 shard, the node emits `transfers-available` for a block other than genesis after the block's execution record is available. The record becomes available after a later finalized block cites it, so this event comes after `block-finalised`. If the report is not available when the block is finalized, the node starts report recovery. Recovery tries again at increasing intervals, up to one minute, until the record is available. Until then, the HTTP report endpoints answer `503`, and gRPC `getEventByHash` answers with the `error` arm. The transfer entries come from the execution record, see [Transfer Behavior](api-reference.md#transfer-behavior).

The `transfers-available` payload:

```json
{
  "event": "transfers-available",
  "schema-version": 1,
  "payload": {
    "block-hash": "abc123...",
    "block-number": 42,
    "deploys": [
      {
        "deploy-id": "def456...",
        "transfers": [
          {
            "from-addr": "1111...",
            "to-addr": "2222...",
            "amount": "1000000",
            "success": true
          }
        ]
      }
    ]
  }
}
```

### Deploy Verdicts

`deploy-verdicts` carries every terminal verdict that one finalization step wrote. A step after a long finality
jump can decide hundreds of deploys, so they arrive in one event. A deploy gets one verdict and never a second.

```json
{
  "event": "deploy-verdicts",
  "schema-version": 1,
  "payload": {
    "verdicts": [
      {"deploy-id": "3044...", "state": "finalized", "rejection-count": 0, "block-hash": "3bfdf56f..."},
      {"deploy-id": "3045...", "state": "expired", "rejection-count": 1, "block-hash": null}
    ]
  }
}
```

| Field | Description |
|-------|-------------|
| `deploy-id` | Hex deploy signature |
| `state` | `finalized`, `expired` or `failed`, the same verdicts as [`GET /api/deploy-finalization-status`](api-reference.md#get-apideploy-finalization-statusdeploy_sig_hex) |
| `rejection-count` | Times a merge rejected the deploy |
| `block-hash` | The latest block that included the deploy; `null` when no block did |

### Stream Lag

A client that reads too slowly loses events. In their place the node sends one `stream-lagged` event with the
number of events lost:

```json
{"event": "stream-lagged", "schema-version": 1, "payload": {"skipped": 12}}
```

The client's view now has a gap. It reads again what it tracks, for example the status of each deploy it waits
for.

### Genesis Ceremony

These fire once during node startup when the genesis block is being created and approved.

| Event | Description | Payload |
|-------|-------------|---------|
| `sent-unapproved-block` | Boot node broadcasts genesis candidate | block-hash |
| `sent-approved-block` | Boot node broadcasts the approved genesis block | block-hash |
| `approved-block-received` | Validator receives the approved genesis block | block-hash |

### Node Lifecycle

| Event | Description | Payload |
|-------|-------------|---------|
| `entered-running-state` | Engine transitions from Initializing to Running | block-hash |
| `node-started` | HTTP/gRPC servers are ready | address |

## Startup Event Replay

Events published during startup (before any WebSocket client can connect) are buffered in memory. When a client connects, these events are replayed before entering the live stream. The buffer is sealed when the engine completes initialization.

This ensures clients receive the full node lifecycle regardless of when they connect:
- `node-started` (HTTP server ready)
- Genesis ceremony events (`sent-unapproved-block`, `block-approval-received`, etc.)
- `entered-running-state` (node is operational)

Events that arrive both via replay and live stream are deduplicated.

## Publish Sites

| Event | Source File |
|-------|------------|
| `block-created` | `casper/src/rust/blocks/proposer/proposer.rs` |
| `block-added` | `casper/src/rust/engine/multi_parent_casper/mod.rs` |
| `block-finalised` | `casper/src/rust/engine/multi_parent_casper/mod.rs` |
| `transfers-available` | `node/src/rust/runtime/setup.rs` (after block report cache warming) |
| `deploy-verdicts` | `casper/src/rust/engine/multi_parent_casper/finalization_runner.rs` |
| `stream-lagged` | `node/src/rust/web/events_info.rs` (per subscriber, not on the event bus) |
| `sent-unapproved-block` | `casper/src/rust/engine/approve_block_protocol.rs` |
| `block-approval-received` | `casper/src/rust/engine/approve_block_protocol.rs` |
| `sent-approved-block` | `casper/src/rust/engine/approve_block_protocol.rs` |
| `approved-block-received` | `casper/src/rust/engine/initializing.rs` |
| `entered-running-state` | `casper/src/rust/engine/engine.rs` |
| `node-started` | `node/src/rust/runtime/node_runtime.rs` |

## Implementation

- **Event bus**: `shared/src/rust/shared/f1r3fly_events.rs` — `F1r3flyEvents` struct with tokio broadcast channel (capacity 100) and startup buffer
- **Event types**: `shared/src/rust/shared/f1r3fly_event.rs` — `F1r3flyEvent` enum with 11 variants
- **WebSocket handler**: `node/src/rust/web/events_info.rs` — handles connection, replay, dedup, and live streaming
- **Transfer extraction**: `node/src/rust/runtime/setup.rs` — `handle_block_finalized()` extracts transfers from block report and publishes `TransfersAvailable`
- **Startup seal**: `node/src/rust/runtime/node_runtime.rs` — calls `seal_startup()` after engine_init completes
