> Last updated: 2026-04-21

# Crate: node (Orchestrator/Entry Point)

**Path**: `node/`

Main binary. Manages node lifecycle, configuration, gRPC/HTTP servers, CLI, and diagnostics.

## Boot Sequence

```
main()
  -> Options::try_parse() (clap CLI)
  -> IF "run" subcommand:
       configuration::builder::build()  (HOCON + CLI merge)
       init_logging(&cfg.logging, Some(&data_dir))
       check_host(), check_ports(), load_private_key_from_file()
       initialize_diagnostics()  (Prometheus, InfluxDB, Zipkin, Sigar)
       node_runtime::start()
         -> NodeIdentifier from TLS certificate
         -> setup_node_program()
              -> Initialize LMDB stores (block, DAG, deploy, eval, play, replay, reporting)
              -> Create RuntimeManager (play/replay) with history
              -> Create Estimator, ValidatorIdentity
              -> Start block ingest (intake, owner, validation workers, request sender)
              -> Create proposer queue (oneshot channels)
              -> Create API services and server instances
         -> Spawn concurrent tasks via JoinSet:
              CasperLoop, UpdateForkChoiceLoop, EngineInit, CasperLaunch,
              BlockIngest, ProposerInstance, HeartbeatProposer, ServersInstances
         -> Monitor tasks, graceful shutdown on SIGTERM/SIGINT
  -> ELSE (CLI subcommand):
       run_cli() -> route to deploy/propose/repl/keygen/status/etc.
```

## Configuration

**Config precedence** (highest wins):
1. CLI arguments (`--native-token-name=X`, `--network-id=Y`, etc.)
2. Config file (`rnode.conf` in data directory)
3. Default config (`defaults.conf` baked into the binary)

**Config build pipeline** (`configuration/mod.rs::build()`):
1. Load embedded `defaults.conf` via HOCON → `HoconLoader::new().load_str(EMBEDDED_DEFAULTS)`. The defaults are baked into the binary at compile time via `include_str!`; no `node/src/main/resources/` directory is required at runtime.
2. Merge user config on top (if `--config-file` is passed or `<data_dir>/rnode.conf` exists) → `default_config.load_file(config_file)`
3. Resolve HOCON substitutions (e.g. `protocol-client.network-id = ${protocol-server.network-id}`)
4. Deserialize merged HOCON into `NodeConf` struct → `merged_config.resolve()`
5. Apply CLI overrides → `node_conf.override_config_values(options)` (via `config_mapper.rs`)
6. Validate → `validate_config(&node_conf)` (e.g. native token non-empty, decimals ≤ 18, quorum ≤ keys)

**Important**: HOCON substitutions resolve in step 3, before CLI overrides in step 5. A CLI flag like `--network-id` must override both `protocol_server.network_id` AND `protocol_client.network_id` because the substitution `${protocol-server.network-id}` already resolved to the HOCON default.

**`NodeConf`** fields:
- `protocol_server` -- P2P (port 40400, network-id, TLS)
- `protocol_client` -- Bootstrap peer, network-id (must match server), timeouts
- `peers_discovery` -- Kademlia (port 40404)
- `api_server` -- gRPC external (40401), internal (40402), HTTP (40403), admin (40405)
- `storage` -- Data directory (default `~/.rnode`)
- `casper` -- Validator key, parents, finalization, heartbeat, genesis block data (bonds, wallets, native token metadata)
- `metrics` -- Prometheus, InfluxDB, Zipkin, Sigar toggles
- `logging` -- Format, sink, file rotation/retention (see [Logging](#logging))
- `dev` -- Dev mode, deployer private key
- `openai` -- LLM integration settings

`peers-discovery.heartbeat-failure-threshold` controls consecutive failed heartbeats and failed outbound connection attempts. The default is 3. A successful heartbeat or connection attempt resets its respective failure count. Heartbeats use `cleanup-interval`. Connection attempts use `lookup-interval`.

### CLI Flag Overrides

The following flags override HOCON configuration at startup. CLI flags always take precedence.

| Flag | HOCON Target | Description |
|------|-------------|-------------|
| `--log-level <EXPR>` | `logging.filter` | EnvFilter expression. `RUST_LOG` still wins if set. |
| `--log-format <FORMAT>` | `logging.format` | `json` (default) or `pretty` for human-readable terminal output. |
| `--log-sink <SINK>` | `logging.sink` | `stdout` (default), `file`, or `both`. File is written to `<data-dir>/logs/node.log`. |
| `--signing-record-path <PATH>` | `casper.signing_record_path` | File recording the last block the validator key signed on each chain. Required with a validator key; keep it on a different volume from the data directory. One process holds it at a time. |
| `--ceremony-master-mode` | `casper.genesis_ceremony.ceremony_master_mode = true` | Enable ceremony master mode (creates genesis block if none found) |
| `--enable-mergeable-channel-gc` | `casper.enable_mergeable_channel_gc = true` | Enable mergeable channel garbage collection |
| `--disable-mergeable-channel-gc` | `casper.enable_mergeable_channel_gc = false` | Disable mergeable channel GC (takes precedence over `--enable-mergeable-channel-gc`) |
| `--enable-block-store-gc` | `casper.enable_block_store_gc = true` | Delete finalized block bodies that no honest validator can still cite (piggybacks on the mergeable-channel GC pass) |
| `--disable-block-store-gc` | `casper.enable_block_store_gc = false` | Disable block-store GC (takes precedence over `--enable-block-store-gc`) |
| `--mergeable-channels-gc-interval` | `casper.mergeable_channels_gc_interval` | Interval between mergeable-channel GC passes, which also run block-store GC |
| `--deploy-lifespan` | `casper.deploy_lifespan` | Blocks a deploy stays valid after its valid-after block. A node with chain data uses the on-chain value instead |
| `--heartbeat-enabled` | `casper.heartbeat_conf.enabled = true` | Enable heartbeat block proposing for liveness |
| `--heartbeat-disabled` | `casper.heartbeat_conf.enabled = false` | Disable heartbeat proposing (takes precedence over `--heartbeat-enabled`) |
| `--heartbeat-check-interval` | `casper.heartbeat_conf.check_interval` | How often the heartbeat loop wakes to evaluate its decision tree |
| `--heartbeat-max-lfb-age` | `casper.heartbeat_conf.max_lfb_age` | LFB age threshold above which stale-LFB recovery may fire |
| `--heartbeat-stale-recovery-min-interval` | `casper.heartbeat_conf.stale_recovery_min_interval` | Minimum LFB/frontier age before stale-recovery, leader-recovery, and pending-deploy backstop are allowed to fire |
| `--heartbeat-deploy-finalization-grace` | `casper.heartbeat_conf.deploy_finalization_grace` | Grace window opened when pending deploys land; relaxes lag caps and bypasses self-propose-cooldown |
| `--heartbeat-advanced-frontier-chase-max-lag` | `casper.heartbeat_conf.advanced.frontier_chase_max_lag` | EXPERIMENTAL. Max lag tolerated for frontier-chase proposals while ahead of LFB |
| `--heartbeat-advanced-pending-deploy-max-lag` | `casper.heartbeat_conf.advanced.pending_deploy_max_lag` | EXPERIMENTAL. Lag threshold above which pending-deploy proposals throttle |
| `--heartbeat-advanced-deploy-recovery-max-lag` | `casper.heartbeat_conf.advanced.deploy_recovery_max_lag` | EXPERIMENTAL. Wider lag cap during the deploy-finalization grace window |
| `--native-token-name` | `casper.genesis_block_data.native_token_name` | Native token display name (genesis-locked) |
| `--native-token-symbol` | `casper.genesis_block_data.native_token_symbol` | Native token ticker symbol (genesis-locked) |
| `--native-token-decimals` | `casper.genesis_block_data.native_token_decimals` | Native token decimal places, 0-18 (genesis-locked) |

**Precedence rules for paired flags**: When both an enable and disable flag are provided for the same setting, the disable flag wins. The config mapper evaluates `--disable-*` after `--enable-*`, so the disable always takes final effect.

### Config Mapping

CLI flags are applied to the parsed `NodeConf` by `config_mapper.rs`:

- `--ceremony-master-mode` unconditionally sets `casper.genesis_ceremony.ceremony_master_mode = true`.
- `--disable-mergeable-channel-gc` / `--enable-mergeable-channel-gc` override `casper.enable_mergeable_channel_gc`. The disable flag is checked first; only if it is absent does the enable flag apply.
- `--disable-block-store-gc` / `--enable-block-store-gc` follow the same pattern for `casper.enable_block_store_gc`. Has no effect when mergeable-channel GC is disabled, since the GC loop that drives it is not spawned.
- `--heartbeat-disabled` / `--heartbeat-enabled` follow the same pattern for `casper.heartbeat_conf.enabled`.

### Diagnose block-store garbage collection

Check that both garbage collection (GC) flags are on. Compare samples from the
same process over several configured GC intervals. One pass can take many
turns. A flat `block_store_gc_deleted` counter alone does not show whether
the collector ran.

| Signal | How to read it |
|---|---|
| `block_store_gc_passes_total` | Counts completed passes that scanned the retry table from the start, including empty passes. |
| `block_store_gc_last_completed_timestamp_seconds` | Unix time of the last such pass. Check freshness before using the gauges. |
| `block_store_gc_partial_passes_total` | A pass resumed from a saved retry cursor and finished only the suffix. It leaves the last full sample intact. |
| `block_store_gc_deferred_total{reason}` | A missing cached floor (`missing_floor`) or a failed committee lookup (`active_set`) deferred work. |
| `block_store_gc_errors_total` | Counts errors that the collector returned to the node loop. |
| `block_store_gc_local_floor` | Height of the [finalized floor](../casper/GLOSSARY.md#finalized-floor) of the local last finalized block. |
| `block_store_gc_effective_floor` | Lowest floor that the pass used for body retention. |
| `block_store_gc_floor_lag` | Local floor minus effective floor, in heights. |
| `block_store_gc_retention_depth` | Sum of the adopted parent depth, the local depth buffer and the adopted deploy lifespan. |
| `block_store_gc_retry_entries` | Number of retry rows that the pass saw before filtering. This measures a scan, not the table size after deletion. |
| `block_store_gc_oldest_retry_height` | Minimum height across those rows, or `-1` for an empty scan. |
| `block_store_gc_retained_total{reason}` | Counts decisions to keep a candidate, once per full pass. The same candidate can count again on the next pass. |

1. If full passes stop, check partial passes, deferrals, errors and
   `mergeable_channels_gc_turn_time_count`. A long pass can still advance by
   pages. The existing `mergeable_channels_gc_active_candidates` gauge does
   not measure the retry backlog.
2. Compare the floors even when the retry table is empty. An old view can
   limit discovery itself. An earlier pass can also have queued rows above
   the current deletion limit.
3. Check the change in each retention counter. `retention_window` means that
   even the local floor protects the body. With `stale_view`, only the lower
   effective floor blocks the depth check. The other reasons are
   `latest_message`, `unfinalized`, `no_children` and `ancestry`.
   The collector normally removes unfinalized rows from the queue separately.
   See `mergeable_channels_gc_dropped_unfinalized`.

For example, a floor of 6,995 and a depth of 325 admit only heights below
6,670. A candidate at 6,670 stays. An ordinary candidate must also be
finalized, have children and belong to the ancestry that all active
validators have moved past. The separate restore-floor rule still applies.

When a full pass deletes no bodies and the floor lag reaches the retention
depth, look for `Block-store GC constrained by an old view`. The warning
gives one limiting block height and a sender prefix. The source is an active
signer's latest message (`active_latest`), a block it cites
(`justification`), or an intervening block on the cited sender's chain
(`sender_history`). The node repeats the warning after an hour or when
the limiting floor changes. Metric labels contain no sender or block IDs.

#### When collection can resume

A validator that has never signed has only a placeholder. A silent active
signer can still propose from its last view. [Block validation](../Glossary.md#block-validation)
can read bodies below the floors of the parents of its first new block.
Neither downtime nor low stake permits deletion.

After the signer catches up, check that peers accept its new blocks. Check
that other active signers update their parents and justifications too. The
collector follows each cited sender back to its lowest cited sequence. One
old citation can still hold the floor down. A committee exit takes effect for
GC when the floor state reflects it. Other signers must still advance past old
references. Each sender's last block remains protected for recovery, even
after exit.

Check for an increase in the effective floor and actual deletions on later
passes. A second old view can limit progress again. The end of a warning
alone does not prove that the backlog cleared.

## gRPC Services

| Service | Port | Methods |
|---------|------|---------|
| **DeployService** | 40401 (external) | `do_deploy`, `show_main_chain`, `get_blocks`, `get_block`, `find_deploy`, `exploratory_deploy`, `last_finalized_block`, `is_finalized`, `bond_status`, `get_data_at_name`, `listen_for_continuation_at_name`, `status`, `machine_verifiable_dag`, `visualize_dag`, `get_blocks_by_heights`, `get_event_by_hash` |
| **ProposeService** | 40402 (internal) | `propose`, `propose_result` |
| **ReplService** | 40402 (internal) | `run` (single command), `eval` (full program) |
| **LspService** | 40402 (internal) | `validate` (Rholang syntax diagnostics) |
| **Transport (P2P)** | 40400 | `packet_handler`, `streamed_blob_handler` |
| **Kademlia RPC** | 40404 | `ping`, `lookup` |

## HTTP REST API

| Port | Purpose |
|------|---------|
| 40403 | Public REST (deploy, blocks, finalization, balance, validators, epoch, status) via Axum |
| 40405 | Admin (propose, propose_result) |

**`/api/status`** returns node identity, network membership, native token metadata, and operational state. HTTP and gRPC endpoints return identical fields:

```json
{
  "version": {"api": "1", "node": "..."},
  "address": "rnode://...",
  "networkId": "testnet",
  "shardId": "root",
  "peers": 4,
  "nodes": 4,
  "minPhloPrice": "1",
  "nativeTokenName": "F1R3CAP",
  "nativeTokenSymbol": "F1R3",
  "nativeTokenDecimals": 8,
  "peerList": [...],
  "lastFinalizedBlockNumber": 1234,
  "isValidator": true,
  "isReadOnly": false,
  "isReady": true,
  "currentEpoch": 12,
  "epochLength": 100,
  "latestBlockNumber": 1237,
  "deployLifespan": 300,
  "maxUserDeploysPerBlock": 128,
  "maxParentDepth": 25,
  "maxPhloLimit": 20000000
}
```

- `lastFinalizedBlockNumber` — block number of the LFB, or -1 if casper not yet initialized
- `isValidator` — true if the node has a configured validator key; this does not confirm current bond status
- `isReadOnly` — true if the node is running in read-only mode
- `isReady` — true after the engine enters Running state; clients can poll this instead of parsing logs
- `latestBlockNumber`, `deployLifespan`, `maxUserDeploysPerBlock`, `maxParentDepth`, `maxPhloLimit` — the chain values a deploy client needs, `null` until casper is up; see the [API reference](api-reference.md#get-apistatus)
- `currentEpoch` — `lastFinalizedBlockNumber / epochLength`
- `epochLength` — blocks per epoch, from genesis configuration

### `GET /api/ready`

Readiness probe for orchestration.

- Returns HTTP 200 `{"ready": true}` once Casper is Running and the node can serve deploys.
- Returns HTTP 503 `{"ready": false}` while Casper is still initializing.
- The container `HEALTHCHECK` and `docker/standalone.yml` use this endpoint, so `docker compose up --wait` and `depends_on: condition: service_healthy` block until the node is deploy-ready.
- A node running the genesis ceremony reports `unhealthy` for the whole window (minutes to hours); raise `--wait-timeout` / probe `failureThreshold` accordingly.
- The container `HEALTHCHECK` probes only the HTTP API. It no longer probes the gRPC API (port 40401) directly, so a failure isolated to the gRPC server does not fail the health check. `/api/ready` reflects Casper engine state shared by both servers, so this is expected to cover the common failure modes.

## View Parameters

All block and deploy endpoints support a `?view=full|summary` query parameter:

| Endpoint | Default | `?view=summary` | `?view=full` |
|----------|---------|-----------------|--------------|
| `GET /api/block/{hash}` | **full** (block + deploys + transfers) | Block header only | — |
| `GET /api/last-finalized-block` | **full** (block + deploys + transfers) | Block header only | — |
| `GET /api/deploy/{id}` | **full** (all deploy fields) | Core fields only | — |
| `GET /api/blocks` | **summary** (block headers) | — | Headers + deploys |
| `GET /api/blocks/{depth}` | **summary** (block headers) | — | Headers + deploys |
| `GET /api/blocks/{start}/{end}` | **summary** (block headers) | — | Headers + deploys |

Single-item lookups default to full. Lists default to summary. Unknown view values fall back to the endpoint's default.

## High-Level Query Endpoints

Convenience endpoints for common queries. Most wrap `exploratory_deploy` with Rholang queries against system contracts — **readonly nodes only** (validators return errors). `/api/epoch` and `/api/bond-status` use direct APIs and work on all node types.

All query endpoints accept an optional `?block_hash=` parameter to query against a specific block's post-state. Defaults to the last finalized block if omitted.

### `GET /api/balance/{address}`

Returns the vault balance for a wallet address. The address must be a native-token address (Base58-encoded, starts with `1111`). Queries the SystemVault contract at `rho:vault:system`.

```json
{"address": "04abc...", "balance": "1000000", "blockNumber": 42, "blockHash": "abc..."}
```

### `GET /api/registry/{uri}`

Looks up a registry URI (e.g. `rho:id:...`). Unwraps the `(true, data)` tuple from the registry — returns the inner data directly. If the URI is not found, returns `"not found"`.

```json
{"uri": "rho:id:abc...", "data": [<RhoExpr>], "blockNumber": 42, "blockHash": "abc..."}
```

### `GET /api/validators`

Returns the active validator set with stake from the PoS contract at `rho:system:pos` (`getBonds`).

```json
{"validators": [{"publicKey": "04abc...", "stake": "100"}], "totalStake": "300", "blockNumber": 42, "blockHash": "abc..."}
```

### `GET /api/epoch`

Returns current epoch info. `epochLength` and `quarantineLength` come from the PoS contract values adopted at startup. `currentEpoch` and `blocksUntilNextEpoch` are derived from the block number. No exploratory deploy runs per request. The endpoint is available on both validators and readonly nodes.

```json
{"currentEpoch": 15, "epochLength": 100, "quarantineLength": 10, "blocksUntilNextEpoch": 3, "lastFinalizedBlockNumber": 1497, "blockHash": "abc..."}
```

### `GET /api/epoch/rewards`

Current epoch rewards from the PoS contract. Readonly only.

### `POST /api/estimate-cost`

Estimate phlogiston cost of Rholang code. Takes `{"term": "..."}`, returns `{"cost": 39, "charges": 52, ...}`. `cost` is what the deploy is billed; `charges` is what its `phloLimit` must cover. Readonly only.

### `GET /api/validator/{pubkey}`

Status of a specific validator — bond and stake. Readonly only.

### `GET /api/bond-status/{pubkey}`

Check if a public key is bonded. Uses `BlockAPI::bond_status` directly — available on all node types.

See [api-reference.md](api-reference.md) for complete endpoint documentation with curl examples.

## Rholang Type System (RhoExpr)

API responses from `explore-deploy`, `data-at-name-by-block-hash`, `registry`, and related endpoints return Rholang values as `RhoExpr` — a JSON-serializable representation of all Rholang types.

### Supported types

| Category | RhoExpr variant | JSON example |
|----------|----------------|-------------|
| **Primitives** | | |
| Boolean | `ExprBool` | `{"ExprBool": {"data": true}}` |
| Integer | `ExprInt` | `{"ExprInt": {"data": "42"}}` |
| Unsigned 64-bit integer | `ExprUint64` | `{"ExprUint64": {"data": "42"}}` |
| Signed 32-bit integer | `ExprInt32` | `{"ExprInt32": {"data": -42}}` |
| Unsigned 32-bit integer | `ExprUint32` | `{"ExprUint32": {"data": 42}}` |
| Unsigned 16-bit integer | `ExprUint16` | `{"ExprUint16": {"data": 42}}` |
| Unsigned 8-bit integer | `ExprUint8` | `{"ExprUint8": {"data": 42}}` |
| String | `ExprString` | `{"ExprString": {"data": "hello"}}` |
| URI | `ExprUri` | `{"ExprUri": {"data": "rho:io:stdout"}}` |
| Bytes | `ExprBytes` | `{"ExprBytes": {"data": "0a1b2c"}}` |
| **Extended numerics** | | |
| Float (f64) | `ExprFloat` | `{"ExprFloat": {"data": 3.14}}` |
| Float32 (f32) | `ExprFloat32` | `{"ExprFloat32": {"data": 2.5}}` |
| BigInt | `ExprBigInt` | `{"ExprBigInt": {"data": "12345678901234567890"}}` |
| BigRational | `ExprBigRat` | `{"ExprBigRat": {"numerator": "1", "denominator": "3"}}` |
| FixedPoint | `ExprFixedPoint` | `{"ExprFixedPoint": {"value": "31415", "scale": 4}}` |
| **Collections** | | |
| Tuple | `ExprTuple` | `{"ExprTuple": {"data": [...]}}` |
| List | `ExprList` | `{"ExprList": {"data": [...]}}` |
| Set | `ExprSet` | `{"ExprSet": {"data": [...]}}` |
| Map | `ExprMap` | `{"ExprMap": {"data": {"key": ...}}}` |
| Par (parallel) | `ExprPar` | `{"ExprPar": {"data": [...]}}` |
| **Unforgeable names** | | |
| Private | `ExprUnforg` | `{"ExprUnforg": {"data": {"UnforgPrivate": {"data": "hex..."}}}}` |
| Deploy ID | `ExprUnforg` | `{"ExprUnforg": {"data": {"UnforgDeploy": {"data": "hex..."}}}}` |
| Deployer ID | `ExprUnforg` | `{"ExprUnforg": {"data": {"UnforgDeployer": {"data": "hex..."}}}}` |
| System auth | `ExprUnforg` | `{"ExprUnforg": {"data": "UnforgSysAuthToken"}}` |
| **Bundle** | `ExprBundle` | `{"ExprBundle": {"data": ..., "read": true, "write": false}}` |
| **Operators** | | |
| Arithmetic | `ExprPlus`, `ExprMinus`, `ExprMult`, `ExprDiv`, `ExprMod` | `{"ExprPlus": {"left": ..., "right": ...}}` |
| Comparison | `ExprLt`, `ExprLte`, `ExprGt`, `ExprGte`, `ExprEq`, `ExprNeq` | `{"ExprEq": {"left": ..., "right": ...}}` |
| Logical | `ExprNot`, `ExprNeg`, `ExprAnd`, `ExprOr` | `{"ExprAnd": {"left": ..., "right": ...}}` |
| String | `ExprConcat`, `ExprInterpolate`, `ExprDiff` | `{"ExprConcat": {"left": ..., "right": ...}}` |
| **Other** | | |
| Pattern match | `ExprMatches` | `{"ExprMatches": {"target": ..., "pattern": ...}}` |
| Method call | `ExprMethod` | `{"ExprMethod": {"target": ..., "name": "method", "args": [...]}}` |
| Variable | `ExprVar` | `{"ExprVar": {"index": 0}}` |
| Process | `ExprUnknown` | `{"ExprUnknown": {"type_name": "Process"}}` |
| Unknown | `ExprUnknown` | `{"ExprUnknown": {"type_name": "..."}}` |

### Design

- **No silent drops**: every Rholang type has a representation. Unknown future types render as `ExprUnknown` with a type name — never silently disappear from responses.
- **Map keys**: any RhoExpr can be a map key. Primitives use natural string representation; complex types are serialized to JSON strings.
- **Sized integer map keys**: a key of type `UInt64`, `Int32`, `UInt32`, `UInt16` or `UInt8` has its type suffix, for example `"5u64"` or `"5u8"`. An `Int` key has no suffix (`"5"`). Keys of different integer types therefore stay separate.
- **64-bit integers in JSON**: `ExprInt` and `ExprUint64` values are decimal strings. JavaScript guarantees exact integers only within `-(2^53-1)..2^53-1`. The string form keeps every value exact. See [64-bit integers and token amounts](api-reference.md#64-bit-integers-and-token-amounts).
- **Extended numerics**: `BigInt`, `BigRat`, and `FixedPoint` are represented as decimal strings (not binary) for client readability. `Float` is IEEE 754 f64.
- **Process-level constructs** (sends, receives, new bindings) are represented as `ExprUnknown { type_name: "Process" }` rather than full AST serialization. These are rarely returned by data queries.
- **Deploy not found**: returns HTTP 404 (not 400) so clients can distinguish "not yet in block" from "invalid request."

### Key files

- `api/web_api.rs` — `RhoExpr` enum, `expr_from_par_proto()`, `expr_from_expr_proto()`, `unforg_from_proto()`, `extract_key_from_expr()`

**See also:** [Exploratory Deploy](exploratory-deploy.md)

## WebSocket Events

The `/ws/events` endpoint on the HTTP port (40403) streams real-time node events. See [websocket-events.md](websocket-events.md) for full documentation.

11 event types are streamed: 3 block lifecycle (`block-created`, `block-added`, `block-finalised`), `transfers-available`, `deploy-verdicts`, 4 genesis ceremony (`sent-unapproved-block`, `block-approval-received`, `sent-approved-block`, `approved-block-received`), and 2 node lifecycle (`entered-running-state`, `node-started`). A client that reads too slowly gets `stream-lagged` in place of the events it lost.

## Deploy Queue

A deploy queue runs next to a validator and serves its client ports, so clients deploy through it as they would to the node. See [deploy-queue.md](deploy-queue.md) for the client API.

Events published during startup are buffered and replayed to clients that connect after the node is running. The buffer is sealed when engine initialization completes.

## Error Handling & Shutdown

`handle_unrecoverable_errors()` in `node_runtime.rs` is the top-level error boundary. Any `Err` from `NodeRuntime::main()` is caught, logged via `tracing::error!`, and the process exits with code 1. This covers:
- Config validation failures (empty token name, invalid decimals)
- Genesis ceremony failures (required signatures not met)
- Token metadata verification mismatch (joiner config disagrees with on-chain state)
- Mergeable-channel cache replay failures at bootstrap: a block missing from the block store, a replay error, or a post-state hash mismatch while repopulating the mergeable-channel cache. A corrupt or partial block store now **fails startup loudly** rather than logging a warning and continuing with a silently incomplete cache — an incomplete cache is a consensus hazard once the node reaches the Running state, so a store that previously appeared to bootstrap successfully can now fail here.
- Any runtime panic or unrecoverable error

The error chain propagates cleanly: `verify_token_metadata_matches_config → Err(CasperError) → ? in casper_launch.launch() → ? in NodeRuntime::main() → handle_unrecoverable_errors → process::exit(1)`. Destructors fire in order; no mid-async process::exit calls.

## API Server Startup

`bind_tcp_listener_with_retry()` in `servers_instances.rs` handles `AddrInUse` resilience for HTTP/Admin servers: 60 attempts with 500ms delay between retries.

`APIServers::build()` in `api_servers.rs` constructs all gRPC services (Repl, Propose, Deploy, LSP) with shared dependencies (engine cell, block store, connections, epoch_length, is_ready). `WebApiImpl` in `web_api.rs` handles the HTTP REST layer and caches config-derived values (network-id, shard-id, native token metadata) for fast `/api/status` responses without per-request config reads. `min-phlo-price`, `epoch-length` and the deploy values (`latestBlockNumber` through `maxPhloLimit`) are read per request from the running casper and its chain-adopted shard conf, so `/api/status` advertises what admission actually enforces; before casper is up, the first two fall back to configuration and the deploy values are `null`. The `is_ready` flag is a shared `AtomicBool` set by the event listener in `setup.rs` when `EnteredRunningState` fires.

## Transfer Extraction

Transfer data (from/to/amount/success) is extracted from block execution reports and inlined on `DeployInfo` for `get_block` and `last_finalized_block` responses. The amount is exact for `Int` and `BigInt` values. HTTP and WebSocket responses give it as a decimal string, and gRPC gives it in `TransferInfo.amountRaw`. See the [transfer API contract](api-reference.md#64-bit-integers-and-token-amounts).

### Architecture

Transfers are extracted from `BlockReportAPI`, which replays blocks using `ReportingRspace` to capture full COMM event data. Results are cached in `ReportStore` — each block is replayed once, then served from cache forever.

```
API handler (get_block / last_finalized_block)
  → BlockReportAPI.block_report(hash, false)
    → ReportStore check (cached? → return immediately)
    → ReportingCasper.trace(block) → full replay → cache in ReportStore
  → extract_transfers_from_report(&report, &transfer_unforgeable)
    → scan COMM events on transfer_unforgeable channel
    → parse from/to/amount/success from produce data
  → populate DeployInfo.transfers / DeployInfoSerde.transfers
```

### Behavior by node type

| Node type | HTTP `transfers` field | gRPC `transfers` / `transfersAvailable` |
|-----------|----------------------|----------------------------------------|
| **Readonly** | `"transfers": [...]` (populated) or `"transfers": []` (no transfers) | `transfers: [...]`, `transfersAvailable: true` |
| **Validator** | Field **omitted** (block replay unavailable) | `transfers: []`, `transfersAvailable: false` |

- HTTP uses `Option<Vec<TransferInfoSerde>>` with `skip_serializing_if = "Option::is_none"` — field absent when `None`
- gRPC uses `repeated TransferInfo` (always present, may be empty) + `bool transfersAvailable` to distinguish

### Key files

- `web/block_info_enricher.rs` — `extract_transfers_from_report()` standalone function, `find_transfers_in_report()` per-deploy scanner
- `web/transaction.rs` — `transfer_unforgeable()` (computes transfer channel Par from SystemVault.rho), `helpers` module for parsing produce event data
- `api/web_api.rs` — `WebApiImpl.enrich_transfers()` for HTTP path
- `api/deploy_grpc_service_v1.rs` — `DeployGrpcServiceV1Impl.enrich_proto_transfers()` for gRPC path
- `runtime/setup.rs` — wires `BlockReportAPI` + `transfer_unforgeable` into API services, proactive cache on finalization events

### Proactive caching

On finalization, a background task calls `block_report_api.block_report(hash, false)` to pre-warm `ReportStore`. On validators this is a no-op (block report rejected). On readonly nodes, the first API query for a block hits the pre-warmed cache.

## Find Deploy Retry

Both gRPC and REST APIs retry `find_deploy` on `DeployNotFoundError`:

| API | Retry Interval | Max Attempts |
|-----|----------------|--------------|
| gRPC | 100ms | 80 |
| REST | 50ms | 1 |

These values are hardcoded (previously configurable via `F1R3_*` env vars, removed in v0.4.10).

## Runtime Instances

**`BlockIngest`** -- Takes received blocks into the DAG: intake, one owner of what the node holds and needs, validation workers, and a request sender. The node supervises its tasks as one critical task. See [Block ingest](../casper/BLOCK_INGEST.md) for the flow, the bounds and the metrics.

**`ProposerInstance`** -- Dequeues proposal requests. Non-blocking locking (try_lock). 5-minute timeout for stuck proposals. Min-interval between proposals is 250ms (hardcoded).

**`HeartbeatProposer`** -- Periodic proposals for network liveness. All heartbeat settings live in `defaults.conf` under the `casper.heartbeat` section and accept CLI overrides. Stable knobs are at the top level; experimental tuning knobs are nested under `advanced.*` and may change shape in a future release.

| HOCON key | Default | Purpose |
|-----------|--------:|---------|
| `heartbeat.enabled` | `true` | Enable the heartbeat proposer. It drives block and finalization cadence across validators, so multi-validator deployments leave it on; a single-node dev shard may set `false` and rely on `autopropose` or operator-triggered proposes |
| `heartbeat.check-interval` | 3s | How often the loop evaluates its decision tree |
| `heartbeat.max-lfb-age` | 3s | LFB age threshold above which stale-LFB recovery may fire |
| `heartbeat.self-propose-cooldown` | 3s | Min interval between self-proposals; gates every routine lane (never the stale-recovery lane, which paces on the interval below) |
| `heartbeat.stale-recovery-min-interval` | derived: 1.5 × `check-interval` | Pacing for stale-LFB recovery and the pending-deploy backstop: both the LFB's age and the validator's own silence must exceed it — at most one recovery proposal per validator per interval. The derived value opens on the second tick after a validator's own block; an explicit value must exceed `check-interval` (startup fails otherwise) |
| `heartbeat.deploy-finalization-grace` | 25s | Grace window opened when pending deploys land; widens lag caps only — never bypasses the cooldown |
| `heartbeat.advanced.frontier-chase-max-lag` | 20 | EXPERIMENTAL. Max lag for frontier-chase proposals while ahead of LFB (0 stops validators contributing under load) |
| `heartbeat.advanced.pending-deploy-max-lag` | 20 | EXPERIMENTAL. Lag threshold above which pending-deploy proposals throttle |
| `heartbeat.advanced.deploy-recovery-max-lag` | 64 | EXPERIMENTAL. Wider lag cap during the deploy-finalization grace window. Must be >= `pending-deploy-max-lag` to take effect (else collapses to that floor). |
| `heartbeat.advanced.empty-frontier-max-unfinalized-blocks` | 12 | Width cap on empty (no-deploy) proposals: above this many unfinalized blocks, empty proposals stop — except one per validator per stale-recovery interval when temporally idle (the consensus-deadlock escape). Must satisfy hard finality-lag backpressure (8) < cap <= max-parent-depth (warned at startup on the local depth; re-judged against the chain-adopted depth at runtime). |

**Deploy grace window**: When a deploy is proposed or finalization-critical parents observed, a grace window opens (default 25s) that allows proposals which would normally be blocked by cooldown/interval constraints.

**Stale LFB recovery**: Open to every bonded validator — once the LFB and the validator's own last proposal are both older than `stale-recovery-min-interval`, it proposes one recovery block per interval. Certification needs mutual witnessing, so recovery is never gated on a leader or on height relations; a temporally idle validator also passes the empty-frontier width cap once per interval (the cap bounds churn to the recovery cadence, never to zero). Deterministic leader selection survives only for the one-shot multi-parent convergence proposal.

## Logging

Structured logging uses the `tracing` crate. The subscriber is initialised from `NodeConf.logging` after config is built, so operators can control it from `rnode.conf`.

### Configuration (`logging { }` in HOCON)

| Key | Default | Values |
| --- | --- | --- |
| `filter` | `"info"` | Any `EnvFilter` expression, e.g. `"info,f1r3fly.casper=debug"` |
| `format` | `"json"` | `"json"` (structured, for aggregators) · `"pretty"` (human-readable, for terminals) |
| `sink` | `"stdout"` | `"stdout"`, `"file"`, or development-only `"both"` |
| `file.rotation` | `"daily"` | `"never"`, `"hourly"`, or `"daily"` |
| `file.retention` | `14` | Maximum archive count. `0` removes only the count limit. |
| `file.max-file-size-bytes` | `104857600` | Positive bytes per file, default 100 MiB. |
| `file.max-total-size-bytes` | `2147483648` | Positive directory bytes, default 2 GiB. Must be at least the per-file limit. |

The file sink writes to `<data-dir>/logs/node.log`. In Docker, the path is `/var/lib/rnode/logs/node.log`.
The byte limits apply to every rotation mode and retention count.
The writer removes the oldest managed archive before another write would exceed the directory budget.
The byte budget counts unrelated regular files but does not permit their removal.
Startup can remove oversized managed logs when an operator reduces the byte limits.

### Deployment policy

Use one log sink for each deployment.
The repository Compose commands select `--log-sink=stdout` before the `run` subcommand.
This root option overrides `logging.sink` in a mounted configuration.
The container stores node output with the `json-file` driver, `max-size: 100m`, and `max-file: "3"`.
The CI port overlays inherit these caps from their base Compose files.

Use `both` only for development.
This setting duplicates each event in the node file and container output.
The duplicate output doubles disk use for the same retained event history before the independent retention limits apply.
Both outputs still need their own storage limits.

To select the bounded file sink, put the root option before `run`:

```bash
node --log-sink=file run
```

The repository guard runs through `cargo test --locked -p supply-chain` in the existing Lint job.
The guard resolves YAML anchors and merge keys, inspects node services, and checks the two supported CI overlay combinations.
The guard refuses missing caps, invalid limits, dual sinks, and unmodeled logging overrides.
Any new Compose include, service extension, or logging tag needs an explicit inspection rule.

The configured container limits do not prove an exact host disk bound.
Large events, filesystem allocation, metadata, and Docker behavior can change actual storage use.
The soak guardian and live deployment checks remain separate requirements.

### Precedence (highest wins)

1. `RUST_LOG` environment variable
2. `--log-level` / `--log-format` / `--log-sink` CLI flags
3. `logging.*` from `rnode.conf` or `defaults.conf`

### Target taxonomy

All explicit `target:` values in the codebase follow the convention `f1r3fly.<area>.<concern>` with underscores. Examples:

```
f1r3fly.casper                       # general consensus events
f1r3fly.casper.compute_parents_post_state.timing
f1r3fly.casper.mem_profile           # RSS memory samples (debug level)
f1r3fly.rspace                       # tuple-space events
f1r3fly.merge.dag_merger.state_changes
f1r3fly.node.transaction
```

To enable mem profiling:
```bash
RUST_LOG="warn,f1r3fly.casper.mem_profile=debug" ./node run ...
```

### JSON output

The JSON layer emits one object per event with `span` and `spans` fields for trace correlation with the OpenTelemetry/Zipkin integration. Example:

```json
{"timestamp":"2026-05-28T12:00:00Z","level":"INFO","target":"f1r3fly.casper","message":"compute-state-started","span":{"name":"run"},"spans":[]}
```

## Diagnostics

`initialize_diagnostics()` sets up:
- Prometheus (`/metrics` HTTP endpoint)
- InfluxDB (HTTP batch and/or UDP reporters)
- Zipkin (OpenTelemetry distributed tracing)
- Sigar (CPU, memory, disk system metrics)

## CLI Subcommands

| Command | Purpose |
|---------|---------|
| `run` | Start node |
| `eval FILE` | Execute Rholang file |
| `repl` | Interactive REPL |
| `deploy PHLO_LIMIT PHLO_PRICE ...` | Deploy contract |
| `propose` | Trigger block proposal |
| `show-block HASH` | Display block |
| `show-blocks DEPTH` | Recent blocks |
| `visualize-dag DEPTH` | DAG structure |
| `keygen PATH` | Generate key pair |
| `last-finalized-block` | Latest finalized block |
| `is-finalized HASH` | Check finalization |
| `bond-status KEY` | Validator bond query |
| `cont-at-name NAMES` | RSpace continuation subscription |
| `status` | Node status |

## Tests

Integration tests in `tests/`: `rho_trie_traverser_test.rs`. Inline tests in `block_info_enricher.rs` (2 unit tests for transfer extraction logic).

**See also:** [Joining an Existing Network](joining-a-network.md) | [node/ crate README](../../node/README.md) | [Docker Setup](../../docker/README.md)

[← Back to docs index](../README.md)
