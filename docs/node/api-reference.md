# API Reference

## Ports

| Port | Protocol | Service |
|------|----------|---------|
| 40401 | gRPC | DeployService (external) |
| 40402 | gRPC | ProposeService (internal) |
| 40403 | HTTP | Public REST API |
| 40405 | HTTP | Admin REST API |

---

## Error Responses

All HTTP endpoints return errors as structured JSON. Every non-2xx response body conforms to this schema:

```json
{
  "error": "block_not_found",
  "message": "Block not found: 3bfdf56f"
}
```

| Field | Description |
|-------|-------------|
| `error` | Machine-readable error kind. Stable across node versions — safe to switch on in client code. |
| `message` | Human-readable description. May change between releases. |

### Status codes

| Code | Meaning | Common `error` values |
|------|---------|----------------------|
| `400` | Client sent invalid input | `invalid_request_body`, `invalid_path_parameter`, `invalid_query_parameter`, `invalid_hash`, `illegal_argument`, `rholang_bad_term`, `readonly_node_required`, `validator_node_required`, `deploy_expired`, `invalid_deploy_window`|
| `404` | Requested resource not found | `block_not_found`, `deploy_not_found`, `endpoint_not_found` |
| `405` | HTTP method not allowed for this path | `method_not_allowed` |
| `415` | Unsupported JSON content type | `invalid_request_body` |
| `422` | Invalid JSON fields or execution failure | `invalid_request_body`, `rholang_execution_error`, `out_of_phlogistons`, `nesting_limit_exceeded`, `user_abort`, `aggregate_error` |
| `409` | Expected state conflict (empty mempool, propose refused) | `no_new_deploys`, `validator_not_bonded`, `not_enough_new_blocks`, `too_far_ahead_of_finalized`, `not_ready` (reason `foreign_signer`) |
| `410` | The retention sweep deleted the requested block or state; consult an archive | `block_pruned`, `pruned_state` |
| `500` | Node-side failure | `interpreter_internal_error`, `runtime_error`, `replay_failure`, `signing_error`, `kv_store_error`, `history_error`, `system_runtime_error`, `stream_error`, `lock_error`, `other_error`, `unknown_error` |
| `502` | Upstream or peer communication failure | `comm_error`, `external_service_error` |
| `503` | Node cannot serve the request yet, retry later | `observer_busy`, `block_unavailable`, `block_not_held`, `not_ready`, `missing_block`, `deploy_pool_busy`, `deploy_admission_busy`, `validator_not_bonded` (a deploy; a refused propose answers `409`) |

A `not_ready` body also carries `reason`: why the node may not sign a block yet. `history_incomplete` (still catching up, or, after a start, waiting for its peers to name the last block of its validator they hold) and `behind_network` (still catching up), `own_block_pending` (bringing in the last block its signing record holds), `recovering` (a restore lost this key's signing record, and the node waits for its peers to commit to its last block; see `recovery` in the status) and, with `409`, `foreign_signer` (this key has a block its signing record does not hold: another process signs with it, or the record was rolled back).

### JSON request validation

JSON endpoints return `400 invalid_request_body` for malformed JSON. Valid JSON with invalid field types or values returns `422 invalid_request_body`.

Unsupported content types return `415 invalid_request_body`. Other extractor failures retain their HTTP status, including `413` for oversized request bodies.

This contract applies to POST `/api/deploy`, `/api/explore-deploy`, `/api/explore-deploy-by-block-hash`, `/api/prepare-deploy`, `/api/data-at-name-by-block-hash`, and `/api/estimate-cost`.

Deploy `phloPrice` requires a canonical unsigned decimal string within uint256 bounds. JSON numbers, signs, leading zeros, fractions, exponents, and values above `2^256 - 1` return `422`.

An `int` deploy parameter requires a canonical decimal string within int64 bounds. A `bigInt` parameter requires a canonical decimal string with absolute value below `2^512`.

Deploy conversion returns `400 illegal_argument` for invalid amounts, hexadecimal values, public keys, signature algorithms, and signatures. The response preserves the validation message.

Invalid deploy parameters return `422 invalid_request_body` during JSON deserialization. This includes invalid parameter names, such as `invalid:name`, and invalid parameter values.

### Read-only-only endpoints on validators

The following endpoints run exploratory deploys internally and are only available on read-only nodes. On validator nodes they return `400 readonly_node_required`:

- `POST /api/explore-deploy`
- `POST /api/explore-deploy-by-block-hash`
- `POST /api/estimate-cost`
- `GET /api/balance/{address}`
- `GET /api/registry/{uri}`
- `GET /api/validators`
- `GET /api/validator/{pubkey}`
- `GET /api/epoch/rewards`

```json
HTTP/1.1 400 Bad Request
Content-Type: application/json

{"error": "readonly_node_required", "message": "Exploratory deploy requires a read-only node"}
```

Route these requests to a read-only node (typically port 40453). `GET /api/status` exposes `isValidator` and `isReadOnly` so clients can pick a target dynamically.

---

## 64-bit integers and token amounts

A JavaScript `Number` guarantees exact integer representation only within `-(2^53-1)..2^53-1`.
The JSON API therefore gives these values as decimal strings:

| Value | Fields |
|-------|--------|
| Rholang integer | `ExprInt.data` and `ExprUint64.data` in every `RhoExpr`, also when nested |
| Vault balance | `balance` in `GET /api/balance/{address}` |
| Validator stake | `stake` and `totalStake` in `GET /api/validators`, `stake` in `GET /api/validator/{pubkey}`, `bonds[].stake` in block info |
| Transfer amount | `transfers[].amount` in block and deploy responses, `amount` in the `transfers-available` WebSocket event |
| Phlo price | `phloPrice` in block, deploy, and `GET /api/pending-deploys` responses, `minPhloPrice` in `GET /api/status`, `data.phloPrice` in `POST /api/deploy` |

- Integer strings use base 10, without an exponent, a decimal point, a plus sign, or leading zeros. A negative value starts with `-`. Negative zero is not valid.
- Token amounts use base units (dust) in the range `0..2^256−1`. Other Rholang integers keep their original meaning.
- The type is always a string. The type does not change with the size of the value.
- Requests accept only the string form. `POST /api/deploy` rejects a JSON number in `data.phloPrice`.
- Parse these fields with an exact integer type, such as JavaScript `BigInt` or Python `int`.
- Phlo quantities (`cost`, `phloLimit`) stay JSON numbers.
- Deploy `parameters` give `int` and `bigInt` values as decimal strings. See [Deploy parameters](#deploy-parameters).
- The trace report (`GET /reporting/trace`) gives raw Rholang terms in protobuf JSON form. Integers in these terms stay JSON numbers.

**Transfer amounts.** The node reads a transfer amount from a Rholang `Int` or `BigInt` without loss. The vault accepts a transfer only when the amount is in `1..2^256−1`. A failed transfer keeps its requested amount and failure details. Its amount can be zero, negative, or above `2^256−1`. The report extractor does not apply a separate bit limit and does not omit a failed attempt because of its amount.

**gRPC.** Protobuf has no 256-bit integer type. The gRPC API gives token amounts as decimal strings in the same canonical form: `TransferInfo.amountRaw` (field 6), `BondInfo.stake`, `DeployInfo.phloPrice`, and `Status.minPhloPrice`. Field 3 of `TransferInfo` is reserved. An unavailable report keeps `transfersAvailable=false`.

A map key that is a tuple, list, or map contains the JSON text of the key value.
Integers in that text are strings, for example `{"ExprInt":{"data":"1"}}`.

---

## HTTP REST API (port 40403)

### `GET /api/status`

Node identity, network membership, and operational state. Available on all node types.

**Parameters:** None

```bash
curl http://localhost:40403/api/status
```

```json
{
  "version": {"api": "1", "node": "F1r3node Rust 0.4.10 ()"},
  "address": "rnode://1e780e5d...@rnode.bootstrap?protocol=40400&discovery=40404",
  "networkId": "testnet",
  "shardId": "root",
  "chainId": "9f2c...e41a",
  "peers": 4,
  "nodes": 4,
  "minPhloPrice": "1",
  "peerList": [
    {"address": "rnode://...", "nodeId": "a5aec03d...", "host": "rnode.validator3", "protocolPort": 40400, "discoveryPort": 40404, "isConnected": true}
  ],
  "nativeTokenName": "F1R3CAP",
  "nativeTokenSymbol": "F1R3",
  "nativeTokenDecimals": 8,
  "lastFinalizedBlockNumber": 28,
  "isValidator": true,
  "isReadOnly": false,
  "isReady": true,
  "currentEpoch": 2,
  "epochLength": 10,
  "latestBlockNumber": 31,
  "deployLifespan": 300,
  "maxUserDeploysPerBlock": 128,
  "maxParentDepth": 25,
  "maxPhloLimit": 20000000,
  "proposeReadiness": "ready",
  "recovery": null,
  "casperProtocolVersion": 7,
  "accountingAuthorityVersion": 8
}
```

| Field | Type | Description |
|-------|------|-------------|
| `version` | object | API and node version |
| `address` | string | Node's rnode:// address |
| `networkId` | string | Network identifier |
| `shardId` | string | Shard identifier |
| `chainId` | string/null | Genesis block hash (hex) of the chain the node follows, the value `genesis-block-hash` pins. `null` until the node knows it |
| `peers` | int | Connected peer count |
| `nodes` | int | Discovered node count |
| `minPhloPrice` | decimal string | Minimum phlogiston price in dust for deploys — the chain-adopted floor once casper is up; until then the local genesis-seed value. `isReady: false` marks every value in this payload provisional |
| `peerList` | array | Detailed peer info with connection status |
| `nativeTokenName` | string | Full token name from genesis |
| `nativeTokenSymbol` | string | Token ticker symbol |
| `nativeTokenDecimals` | int | Decimal places (dust per token = 10^decimals) |
| `lastFinalizedBlockNumber` | int | LFB block number. `-1` if casper not yet initialized |
| `isValidator` | bool | `true` if the node has a configured validator key; this does not confirm current bond status |
| `isReadOnly` | bool | `true` if running in read-only mode |
| `isReady` | bool | `true` after engine enters Running state |
| `currentEpoch` | int | `lastFinalizedBlockNumber / epochLength` |
| `epochLength` | int | Blocks per epoch, from genesis configuration |
| `latestBlockNumber` | int/null | Number of the next block: the highest block number in this node's DAG plus one. `null` until casper is up |
| `deployLifespan` | int/null | Blocks a deploy stays includable after its `validAfterBlockNumber`. `null` until casper is up |
| `maxUserDeploysPerBlock` | int/null | Most user deploys one block carries. `null` until casper is up |
| `maxParentDepth` | int/null | How far below the tip a block may cite, in blocks. `null` until casper is up |
| `maxPhloLimit` | int/null | Largest `phloLimit` a deploy may declare, the chain-adopted cap. On protocol 7, the value is the smaller of that cap and the block demand cap of the shard resource policy. `null` until casper is up |
| `casperProtocolVersion` | int/null | Casper protocol version of the shard, from its approved block. 7 is the cost-accounted protocol. `null` until casper is up |
| `accountingAuthorityVersion` | int | Version of the node accounting module (8). It is independent of the protocol version |
| `proposeReadiness` | string/null | Whether the last proposal attempt was free to sign: `ready`, or the `not_ready` reason that held it (`history_incomplete`, `behind_network`, `own_block_pending`, `recovering`, `foreign_signer`). `null` on a node without a proposer and before its first attempt |
| `recovery` | object/null | The recovery of this node's validator, while a restore that lost its signing record holds it; `null` otherwise. `recoveryId` and `anchorHash` (hex) name the recovery and the block the restore started from. `committers` is the number of peers whose latest block this node holds commits to it; `committedStake` and `committeeStake` (decimal strings) are their stake and the committee's with this validator left out. `quorum` is `true` once the committers hold the quorum the recovery needs: the validator then signs its recovery at its next proposal |

The values from `latestBlockNumber` to `maxParentDepth` let a deploy client, such as a
[deploy queue](deploy-queue.md), choose `validAfterBlockNumber` and pace its deploys.

---

### `GET /api/ready`

Readiness probe. Returns HTTP 200 with `{"ready": true}` once the Casper engine has entered the Running state and the node can serve deploys and exploratory deploys. Returns HTTP 503 with `{"ready": false}` while Casper is still initializing (genesis ceremony, or last-finalized-state sync on an observer).

Unlike `GET /api/status`, which answers 200 throughout startup, this endpoint fails until the node is deploy-ready, so it works directly as a container health check (`docker compose up --wait`, `depends_on: condition: service_healthy`) and as a Kubernetes `httpGet` readiness probe without needing `jq`.

A node running the genesis ceremony (minutes to hours) reports `unhealthy` for the whole window, because it cannot serve deploys yet. Operators spanning a long genesis raise `--wait-timeout` (Docker Compose) or probe `failureThreshold` / `start_period` (Kubernetes, Docker `HEALTHCHECK`) accordingly.

---

### Block Endpoints

All block endpoints support `?view=full|summary`. Single-item endpoints default to **full** (includes deploys). List endpoints default to **summary** (block headers only, deploys omitted).

#### `GET /api/block/{hash}`

Get a block by hash or hex prefix. Default view: full.

| Parameter | Location | Required | Description |
|-----------|----------|----------|-------------|
| `hash` | path | yes | Full 64-char hex block hash, or a hex prefix of at least 6 characters for prefix lookup |
| `view` | query | no | `full` (default) or `summary` |

```bash
curl http://localhost:40403/api/block/3bfdf56f...
curl "http://localhost:40403/api/block/3bfdf56f...?view=summary"
```

Full response includes `blockInfo` (header with `isFinalized`) + `deploys` array. Summary omits `deploys`.

Each deploy includes `parameters` when its signed data contains named values.
The JSON format matches [`data.parameters`](#deploy-parameters) in deploy submissions.
The node omits empty parameter arrays.
Full block lists and trace reports use the same parameter format.
Summary block responses omit deploy data, including parameters.

| Status | Condition |
|--------|-----------|
| `200` | Block found |
| `400` | Hash shorter than 6 chars or contains non-hex characters (`invalid_hash`) |
| `404` | No block matching the hash or prefix (`block_not_found`) |
| `500` | Node-side failure |

#### `GET /api/last-finalized-block`

Get the last finalized block. Default view: full.

| Parameter | Location | Required | Description |
|-----------|----------|----------|-------------|
| `view` | query | no | `full` (default) or `summary` |

```bash
curl http://localhost:40403/api/last-finalized-block
curl "http://localhost:40403/api/last-finalized-block?view=summary"
```

#### `GET /api/blocks/{depth}`

Get recent blocks by depth. Default view: summary.

| Parameter | Location | Required | Description |
|-----------|----------|----------|-------------|
| `depth` | path | yes | Number of most-recent blocks to return; clamped to the configured maximum |
| `view` | query | no | `summary` (default) or `full` |

```bash
curl http://localhost:40403/api/blocks/5
curl "http://localhost:40403/api/blocks/5?view=full"
```

#### `GET /api/blocks/{start}/{end}`

Get blocks by height range. Default view: summary.

| Parameter | Location | Required | Description |
|-----------|----------|----------|-------------|
| `start` | path | yes | Start block height (inclusive) |
| `end` | path | yes | End block height (inclusive); clamped to the configured maximum range |
| `view` | query | no | `summary` (default) or `full` |

```bash
curl http://localhost:40403/api/blocks/100/110
```

#### `GET /api/blocks`

Get the most recent block. Default view: summary.

| Parameter | Location | Required | Description |
|-----------|----------|----------|-------------|
| `view` | query | no | `summary` (default) or `full` |

```bash
curl http://localhost:40403/api/blocks
```

#### `GET /api/is-finalized/{hash}`

Check if a block is finalized. Returns `true` or `false`.

| Parameter | Location | Required | Description |
|-----------|----------|----------|-------------|
| `hash` | path | yes | Full 64-char hex block hash |

```bash
curl http://localhost:40403/api/is-finalized/3bfdf56f...
```

---

### Deploy Endpoints

#### `POST /api/deploy`

Submit a signed deploy to the network. Validator nodes only.

**Request body:**

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `data.term` | string | yes | Rholang source code |
| `data.timestamp` | int | yes | Deploy timestamp (ms since epoch) |
| `data.phloPrice` | decimal string | yes | Phlogiston price per unit in dust, in [0, 2^256-1]. JSON numbers are rejected. |
| `data.phloLimit` | int | yes | Maximum phlogiston to consume |
| `data.validAfterBlockNumber` | int | yes | Deploy valid after this block number. It must be above `latestBlockNumber - deployLifespan` and at most `latestBlockNumber + maxParentDepth` (see [`GET /api/status`](#get-apistatus)) |
| `data.shardId` | string | yes | Target shard (e.g. `"root"`) |
| `data.parameters` | array | no | Named Rholang values. The default is an empty array. |
| `deployer` | string | yes | Deployer public key (hex) |
| `signature` | string | yes | Deploy signature (hex) |
| `sigAlgorithm` | string | yes | Signature algorithm (`"secp256k1"`) |

```bash
curl -X POST http://localhost:40413/api/deploy \
  -H 'Content-Type: application/json' \
  -d '{
    "data": {
      "term": "new stdout(`rho:io:stdout`) in { stdout!(42) }",
      "timestamp": 1700000000000,
      "phloPrice": "10",
      "phloLimit": 100000,
      "validAfterBlockNumber": 0,
      "shardId": "root"
    },
    "deployer": "04abc...",
    "signature": "3044...",
    "sigAlgorithm": "secp256k1"
  }'
```

| Status | Condition |
|--------|-----------|
| `200` | Deploy accepted; body is the deploy ID (hex string) |
| `400` | Malformed JSON causes `invalid_request_body`. Invalid amounts after decoding, hexadecimal values, public keys, algorithms, and signatures cause `illegal_argument`. An invalid term causes `rholang_bad_term`. Admission failures cause `illegal_argument`: read-only node, shard ID mismatch, forbidden key, phlo price below minimum, or phlo limit above `maxPhloLimit`. A closed validity window or a past expiration timestamp causes `deploy_expired`. A `validAfterBlockNumber` above `latestBlockNumber + maxParentDepth` causes `invalid_deploy_window`. |
| `409` | The node already holds the signature (`duplicate_deploy`) |
| `410` | A local operator evicted this signed deploy (`deploy_evicted`) |
| `413` | The deploy record is larger than `casper.deploy-admission.max-bytes` (`deploy_too_large`); do not retry |
| `415` | Unsupported content type (`invalid_request_body`) |
| `422` | Invalid JSON field type or value, including deploy parameter names and values, or execution failure (`invalid_request_body`, `rholang_execution_error`, `out_of_phlogistons`, `nesting_limit_exceeded`, `user_abort`) |
| `500` | Node-side failure (`interpreter_internal_error`, `replay_failure`, `signing_error`) |
| `502` | Peer communication failure (`comm_error`) |
| `503` | The deploy pool is at its record or byte limit (`deploy_pool_busy`), admission changed during its attempts or the submission limit is reached (`deploy_admission_busy`), or the node's validator is not bonded (`validator_not_bonded`). Retry the same signed deploy later, or send it to another validator |

Deploy admission checks the node's validator against the last finalized block's committee. Proposal checks the selected parent's committee. These sets can differ during the finality gap after a bond change.

##### Deploy admission headers

| Header | Direction | Description |
|--------|-----------|-------------|
| `x-queue-admission` | request | Optional 64-digit hexadecimal admission receipt from a deploy queue. The validator stores the receipt with the newly admitted deploy, and a later `evict-owned` request on the local mempool socket compares against it. A value that is not 64 hexadecimal digits returns `400 Bad Request`. A duplicate submission keeps the receipt stored with the first admission. |
| `x-deploy-refusal` | response | Set to `phlo_limit_above_cap` on a `400` response when `data.phloLimit` is above the node's `maxPhloLimit`. |

##### Deploy parameters

A deploy parameter supplies a typed value through `rho:deploy:param:<name>`.
The deploy signature covers parameter names, values, and array order.
The node rejects changes to these fields after signing.

```json
{
  "parameters": [
    {"name": "items", "value": {"type": "list", "value": [
      {"type": "int", "value": "-42"},
      {"type": "bigInt", "value": "10000000000000000000"},
      {"type": "nil"}
    ]}}
  ]
}
```

```rholang
new items(`rho:deploy:param:items`), stdout(`rho:io:stdout`) in {
  stdout!(*items)
}
```

| JSON `type` | JSON `value` |
|-------------|--------------|
| `bool` | A Boolean. |
| `int` | A signed 64-bit integer as a canonical decimal string. The Rholang value is an `Int`. |
| `bigInt` | A canonical decimal string with an absolute value below `2^512`. The Rholang value is a `BigInt`, for example a token amount. |
| `string` | A string. |
| `bytes` | An array of integers from 0 through 255. |
| `tuple`, `list`, `set` | An array of typed values. |
| `map` | An array of objects with typed `key` and `value` fields. |
| `nil` | Omit the `value` field. |
| `uri` | A URI string, used as a Rholang value. |

Lists and tuples preserve element order.
Sets remove duplicate values and use Rholang ordering.
Maps use Rholang key ordering and reject duplicate keys, including equivalent set keys.
A URI parameter does not grant access to a system process.

Parameter names must be unique and match `[A-Za-z_][A-Za-z0-9_]*`.
Each name can contain at most 256 bytes.
A deploy can contain at most 50 parameters, 32 nesting levels, and 10,000 values.
The total data budget is 1 MiB, including names, string data, byte data, and eight bytes per value.
Transport limits also apply.

Deploys without parameters retain their protobuf bytes and signatures.
JSON output omits an empty parameter array.

The deploy storage and rejected buffer store every record as protobuf with the `F1R3DEP` prefix, version byte `0x02` and a payload fingerprint.
A record in any other format, including records from node versions that stored the phlo price as a 64-bit integer, moves to quarantine on its first read.
See [Invalid records in the local deploy stores](../block-storage/README.md#invalid-records-in-the-local-deploy-stores).

The earlier Scala implementation used protobuf field 13 for parameters.
This Rust schema uses field 13 for `expirationTimestamp` and field 14 for parameters.
Primitive value fields retain their original numbers, including `sint64` for integers.

To migrate a client from that Scala schema:

1. Generate the client types from this repository's protobuf files.
2. Encode parameters in field 14 with the recursive value schema.
3. Apply the name, size, and nesting limits above.
4. Sign the deploy again with its new protobuf bytes.

The Scala implementation permitted larger byte parameters.
Clients must apply the total data budget before they sign a deploy for this schema.
Nodes that use the earlier schema cannot validate these parameter signatures.
All validators must use a compatible schema before the network accepts deploy parameters.

#### `GET /api/deploy/{deploy_id}`

Get deploy execution details by deploy ID.

| Parameter | Location | Required | Description |
|-----------|----------|----------|-------------|
| `deploy_id` | path | yes | Hex-encoded deploy ID (deploy signature) |
| `view` | query | no | `full` (default) or `summary` |

```bash
curl http://localhost:40403/api/deploy/abc123...
curl "http://localhost:40403/api/deploy/abc123...?view=summary"
```

**Full response fields:**

| Field | Type | Description |
|-------|------|-------------|
| `deployId` | string | Deploy signature ID |
| `blockHash` | string | Containing block hash |
| `blockNumber` | int | Containing block number |
| `timestamp` | int | Block timestamp |
| `cost` | int | Phlogiston consumed |
| `errored` | bool | Whether execution failed |
| `isFinalized` | bool | Whether the containing block is finalized |
| `deployer` | string | Deployer public key (full only) |
| `term` | string | Rholang source (full only) |
| `systemDeployError` | string | System deploy error message (full only) |
| `phloPrice` | decimal string | Phlo price in dust (full only) |
| `phloLimit` | int | Phlo limit (full only) |
| `sigAlgorithm` | string | Signature algorithm (full only) |
| `validAfterBlockNumber` | int | Valid-after constraint (full only) |
| `transfers` | array/null | Transfer list or null on validators (full only). Each `amount` is a decimal string, see [64-bit integers and token amounts](#64-bit-integers-and-token-amounts) |
| `parameters` | array | Named Rholang values from the signed deploy. The node omits this field in summary responses and when no parameters exist. |

**Summary** returns only: `deployId`, `blockHash`, `blockNumber`, `timestamp`, `cost`, `errored`, `isFinalized`.

| Status | Condition |
|--------|-----------|
| `200` | Deploy found |
| `400` | Deploy ID is not valid hex (`invalid_hash`) |
| `404` | No deploy with this ID found in any finalized block (`deploy_not_found`) |
| `500` | Node-side failure |

#### `GET /api/deploy-finalization-status/{deploy_sig_hex}`

Query the canonical-state finalization status of a deploy by its signature.

Prefer this over polling `is-finalized` on the containing block. A block can finalize while some of its deploys' effects are dropped during a merge — polling by block hash would return `true` misleadingly.

| Parameter | Location | Required | Description |
|-----------|----------|----------|-------------|
| `deploy_sig_hex` | path | yes | Hex-encoded deploy signature (with or without `0x` prefix) |

```bash
curl http://localhost:40403/api/deploy-finalization-status/3044...
```

```json
{"state": "Finalized", "rejection_count": 0, "latest_block_hash": "3bfdf56f..."}
```

Possible `state` values: `Finalized`, `Failed`, `Pending`, `Expired`. A [deploy queue](deploy-queue.md) also
answers `Rejected`.

| Field | Type | Description |
|-------|------|-------------|
| `state` | string | Deploy finalization state |
| `rejection_count` | int | Number of times the deploy was rejected during finalization |
| `latest_block_hash` | string/null | Hex block hash where the deploy was last seen; `null` if never included |
| `basis_block_hash` | string/null | Verdict basis hash. This endpoint returns `null`. |
| `basis_block_height` | int/null | Verdict basis height. This endpoint returns `null`. |

| Status | Condition |
|--------|-----------|
| `200` | Status determined |
| `400` | Signature is not valid hex (`invalid_hash`) |
| `500` | Node-side failure |

**Protocol 7.** The v6 executor runs each deploy in the canonical order, and the node gives each status from that execution.
The block that carries the deploy can be at any position in the DAG, a side parent of a merge included.

| `state` | Condition at protocol 7 |
|---------|-------------------------|
| `Finalized` | A canonical record at or below the verdict basis ran the deploy and the deploy completed. The node does not wait for the contestability bound. |
| `Failed` | A canonical record at or below the verdict basis ran the deploy, the deploy did not complete, and the basis is past the contestability bound. The outcomes are `UserFailure`, `Exhausted`, `Conflicted` and `Overdrawn`. The signature cannot run again. |
| `Expired` | The basis is past the contestability bound, and no canonical record ran the deploy. |
| `Pending` | Every other case. This includes a basis that the executor has not fixed and a run in a record above the basis. It also includes an executor outcome that the node cannot read. |

The [contestability bounds](../rev-stacks/decisions/FX-17.md#contestability-bounds) use the height of the floor of the node's adopted last finalized block (LFB).

#### Waiting for a verdict when progress stops

A deploy can stay `Pending` indefinitely if the verdict basis stops before the deploy meets a terminal rule. A client can set a deadline for its poll or watch. The deadline ends the client's wait and leaves the deploy status unchanged. The client can query the same signature later.

Clients can compare `latestBlockNumber` and `lastFinalizedBlockNumber` across [node status responses](#get-apistatus) to report the progress that node observes. These fields give the next block number and the LFB height, respectively. The verdict basis can be below the LFB. Unchanged values show that this node observed no progress in those heights.

`expirationTimestamp` controls admission and block validation. The verdict rules use finalized heights and deploy facts.

#### `POST /api/deploy-finalization-status`

Send the saved signed JSON used for [deploy submission](#post-apideploy).
The HTTP and gRPC endpoints validate the deploy amounts, parameters, signature, and shard.
If the lifecycle register has a record for the signature, the node returns that status.
Otherwise, the node uses the floor of its adopted last finalized block as the verdict basis.

An unknown deploy can return `Expired` when the floor height exceeds
`validAfterBlockNumber + deployLifespan + maxParentDepth + 256`, with signed 64-bit saturating addition.
The additional 256 blocks allow for floor lag on the merge path.
The carrier index must also cover the first possible carrier height.
It must show that the signature is absent at every indexed height. An indexed carrier awaiting validation keeps the status `Pending`.

The status stays `Pending` at or below the bound and when contestability is unlimited.
An unresolved floor, a restore gap, or incomplete carrier index coverage also keeps the status `Pending`.
Admission and block validation use `expirationTimestamp`. Reconciliation uses finalized block heights.

The finalizer retains carrier-index rows down to the reconciliation horizon plus two deploy lifespans.
This covers a basis lag of up to one deploy lifespan.
After the basis passes the bound, the rows remain provable for about one more lifespan.
If the basis lags farther, or the query arrives after the rows are pruned, the answer stays `Pending`
because absence is no longer provable.
Use the `basis_block_height` from an earlier `Pending` response to query as soon as the basis passes the bound.

```bash
curl -X POST http://localhost:40403/api/deploy-finalization-status \
  -H 'Content-Type: application/json' \
  --data-binary @signed-deploy.json
```

```json
{"state": "Expired", "rejection_count": 0, "latest_block_hash": null, "basis_block_hash": "3bfdf56f...", "basis_block_height": 1234}
```

| Field | Type | Description |
|-------|------|-------------|
| `basis_block_hash` | string/null | Hex hash of the basis block. Register answers and queries with an unresolved floor return `null`. |
| `basis_block_height` | int/null | Height of that basis block |

The gRPC `deployFinalizationStatus` method shares the node's pre-decode request limit with `doDeploy`.
When all slots are in use, the response carries the service error `deploy_admission_busy`.

For `Pending`, keep the reservation. A register verdict of `Finalized` means the deploy already took effect.

| Status | Condition |
|--------|-----------|
| `200` | Status determined |
| `400` | Malformed JSON (`invalid_request_body`); invalid amounts, keys, signature, or a deploy of a foreign shard (`illegal_argument`) |
| `413` | Request body exceeds the size limit |
| `415` | Unsupported content type |
| `422` | Invalid JSON field type or missing required field |
| `500` | Node-side failure |
| `503` | All signed deploy request slots are in use (`deploy_admission_busy`) |

#### `GET /api/pending-deploys`

Bulk snapshot of deploys currently queued in the node's local proposer pools: `deploy_storage` (submitted, not yet proposed) and `rejected_deploy_buffer` (recovering after a merge conflict). Each entry carries an `isRejected` flag so consumers can distinguish fresh deploys from recovery-backlog deploys.

This HTTP response does not include deploy parameters.
After block inclusion, use the full deploy or block response to read parameters.

The queue is **node-local**: deploys never gossip between nodes, so an observer (read-only) node always answers `{"deploys": [], "totalAvailable": 0}` — it rejects `doDeploy`, so it never holds pending deploys. Route this request to a validator. For deploy status that is consistent across nodes, use `GET /api/deploy-finalization-status/{sig}` instead, which is DAG-derived.

Already-included, future (`validAfterBlockNumber` ahead of the tip), and expired deploys are filtered out; a signature sitting in both pools is reported once with `isRejected: true`.

**Parameters:**

| Parameter | Location | Required | Description |
|-----------|----------|----------|-------------|
| `deployer` | query | no | Hex-encoded deployer public key; omit to return all pending deploys |

```bash
curl http://localhost:40403/api/pending-deploys
curl http://localhost:40403/api/pending-deploys?deployer=04abc...
```

```json
{
  "deploys": [
    {
      "term": "@1!(1)",
      "timestamp": 1700000000000,
      "phloPrice": "1",
      "phloLimit": 90000,
      "validAfterBlockNumber": 0,
      "shardId": "",
      "deployer": "04abc...",
      "sig": "3044...",
      "sigAlgorithm": "secp256k1",
      "expirationTimestamp": null,
      "isRejected": false
    }
  ],
  "totalAvailable": 1
}
```

| Field | Type | Description |
|-------|------|-------------|
| `deploys` | array | Pending deploys, sorted by `(timestamp, sig)` |
| `totalAvailable` | int | Count before cap truncation. If `totalAvailable > deploys.length`, more entries exist than returned |
| `deploys[].isRejected` | bool | `true` = rejected-recovery buffer (merge conflict), `false` = fresh in deploy_storage |

Each response contains at most 100 entries. Compare `totalAvailable` with the array length to detect truncation.

| Status | Condition |
|--------|-----------|
| `200` | Snapshot taken |
| `400` | Deployer key is not valid hex (`invalid_public_key`) |
| `500` | Node-side failure (including bootstrapping node, Casper not yet initialised) |

#### `GET /api/prepare-deploy`

Get the next sequence number for the node's validator (or `-1` if not a validator). Use `seqNumber` as `validAfterBlockNumber` in the deploy data — it is the validator's next expected sequence number, not the deployer's.

**Parameters:** None

```bash
curl http://localhost:40403/api/prepare-deploy
```

```json
{"names": [], "seqNumber": 20}
```

#### `POST /api/prepare-deploy`

Same as GET, but additionally pre-generates the unforgeable private names a deploy will create. A deploy's names derive from its deployer, timestamp and `validAfterBlockNumber`. Equivalent to gRPC `previewPrivateNames`.

**Request body:**

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `deployer` | string | yes | Deployer public key (hex) |
| `timestamp` | int | yes | Deploy timestamp (ms since epoch) |
| `validAfterBlockNumber` | int | yes | The deploy's `validAfterBlockNumber` |
| `nameQty` | int | yes | Number of unforgeable names to generate (max 1024) |

```bash
curl -X POST http://localhost:40403/api/prepare-deploy \
  -H 'Content-Type: application/json' \
  -d '{"deployer": "04abc...", "timestamp": 1700000000000, "validAfterBlockNumber": 120, "nameQty": 2}'
```

```json
{
  "names": ["a1b2c3...", "d4e5f6..."],
  "seqNumber": 20
}
```

The `names` array contains hex-encoded unforgeable names that will be produced by the deployer at the given timestamp. Clients can use these to pre-sign contracts that create private channels before deploying.

| Status | Condition |
|--------|-----------|
| `200` | Sequence number and (optionally) names returned |
| `400` | Malformed body or invalid deployer hex (`invalid_request_body`, `invalid_hash`) |
| `415` | Unsupported content type (`invalid_request_body`) |
| `422` | Invalid JSON field type or value (`invalid_request_body`) |
| `500` | Node-side failure (`runtime_error`) |

---

### Exploratory Deploy

Execute Rholang code in read-only mode. No block is created, no phlogiston is consumed. **Read-only nodes only.**

#### `POST /api/explore-deploy`

Execute against the last finalized block (LFB) post-state. Unfinalized DAG-tip state is not visible.

**Request body:**

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `term` | string | yes | Rholang source code |

```bash
curl -X POST http://localhost:40453/api/explore-deploy \
  -H 'Content-Type: application/json' \
  -d '{"term": "new ret in { ret!(42) }"}'
```

| Status | Condition |
|--------|-----------|
| `200` | Execution succeeded; returns channel data |
| `400` | Malformed body, invalid Rholang, or node is not read-only (`invalid_request_body`, `rholang_bad_term`, `readonly_node_required`) |
| `415` | Unsupported content type (`invalid_request_body`) |
| `422` | Invalid JSON field type or value, or execution failure (`invalid_request_body`, `rholang_execution_error`, `out_of_phlogistons`, `nesting_limit_exceeded`, `user_abort`) |
| `500` | Node-side failure (`interpreter_internal_error`) |
| `502` | External service failure (`external_service_error`) |
| `503` | Exploratory capacity is occupied (`observer_busy`); carries `Retry-After` |
| `504` | Execution exceeded the configured deadline (`exploratory_timeout`) |

The phlogiston limit is the authoritative execution bound. The wall-clock deadline is best-effort because timeout observation requires interpreter execution to yield, and capacity remains occupied until cancelled work terminates.

#### `POST /api/explore-deploy-by-block-hash`

Execute against a specific block's post-state.

**Request body:**

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `term` | string | yes | Rholang source code |
| `blockHash` | string | yes | Full 64-char hex block hash, or a hex prefix of at least 6 characters |
| `usePreStateHash` | bool | no | Use pre-state instead of post-state (default: false) |

The node resolves `blockHash` before it takes exploratory capacity, so a target error answers before `observer_busy`.

```bash
curl -X POST http://localhost:40453/api/explore-deploy-by-block-hash \
  -H 'Content-Type: application/json' \
  -d '{"term": "new ret in { ret!(42) }", "blockHash": "3bfdf56f...", "usePreStateHash": false}'
```

| Status | Condition |
|--------|-----------|
| `200` | Execution succeeded; returns channel data |
| `400` | Malformed body, invalid Rholang, a block hash shorter than 6 characters or with non-hex characters, or node is not read-only (`invalid_request_body`, `rholang_bad_term`, `invalid_hash`, `readonly_node_required`) |
| `415` | Unsupported content type (`invalid_request_body`) |
| `404` | No block matches the hash or prefix (`block_not_found`) |
| `410` | The retention sweep deleted the block (`block_pruned`) or its state (`pruned_state`); consult an archive |
| `422` | Invalid JSON field type or value, or execution failure (`invalid_request_body`, `rholang_execution_error`, `out_of_phlogistons`, `nesting_limit_exceeded`, `user_abort`) |
| `500` | Node-side failure (`interpreter_internal_error`) |
| `502` | External service failure (`external_service_error`) |
| `503` | The node knows the block but does not hold its body yet (`block_unavailable`), or exploratory capacity is occupied (`observer_busy`, carries `Retry-After`) |
| `504` | Execution exceeded the configured deadline (`exploratory_timeout`) |

---

### Data Query

#### `POST /api/data-at-name-by-block-hash`

Query data at a Rholang name in a specific block's post-state.

At protocol 1, the node reads the state only when a deploy log in the block touches the name. Otherwise it returns no data.

At protocol 7, the node reads the block's state for every name. A protocol 7 block's pre-state and post-state are both its proposer's attested root.
That root has the effects of deploys at or below the attested canonical position, and not the effects of the block's own deploys.
To read a deploy's result, wait for `Finalized` from the [deploy finalization status](#get-apideploy-finalization-statusdeploy_sig_hex). Then read at the last finalized block, and read again while the answer is empty.

**Request body:**

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `par` | object | yes | Rholang `Par` (protobuf JSON) identifying the channel |
| `blockHash` | string | yes | Block hash to query against |
| `usePreStateHash` | bool | no | Use pre-state instead of post-state (default: false) |

```bash
curl -X POST http://localhost:40453/api/data-at-name-by-block-hash \
  -H 'Content-Type: application/json' \
  -d '{
    "par": {"unforgeables": [{"g_private_body": {"id": "..."}}]},
    "blockHash": "3bfdf56f...",
    "usePreStateHash": false
  }'
```

| Status | Condition |
|--------|-----------|
| `200` | Data found |
| `400` | Malformed body or invalid block hash (`invalid_request_body`, `invalid_hash`) |
| `415` | Unsupported content type (`invalid_request_body`) |
| `422` | Invalid JSON field type or value (`invalid_request_body`) |
| `404` | Specified block not found (`block_not_found`) |
| `500` | Node-side failure (`interpreter_internal_error`) |

---

### Reporting

Block execution trace. **Read-only nodes only** (requires block report replay). Available when the node is started with reporting enabled.

#### `GET /reporting/trace`

Full per-deploy execution trace for a block — every produce, consume, and COMM event for every user deploy and system deploy. Use for debugging orphan sends and auditing contract execution.

| Parameter | Location | Required | Description |
|-----------|----------|----------|-------------|
| `blockHash` | query | yes | Full 64-char hex block hash |
| `forceReplay` | query | no | If `true`, discard any cached trace and re-replay the block (default: `false`) |

```bash
curl "http://localhost:40453/reporting/trace?blockHash=3bfdf56f...&forceReplay=false"
```

```json
{
  "report": { "deploys": [ ... ], "systemDeploys": [ ... ] }
}
```

A slash in `systemDeploys` carries `issuerPublicKey` and its evidence, in one of two forms:

| Evidence | Fields |
|----------|--------|
| Equivocation | `first`, `second`: the commitments of the two blocks one sender signed at one sequence number, ordered by block hash; `firstLink`, `secondLink`: each block's proof of the previous block it names and of its statements (base64 protobuf `EvidenceLinkProto`) |
| False recovery commitment | `lyingBlock`: the commitment of the block carrying the commitment; `lie`: the proof that its signer's own blocks show the commitment false (base64 protobuf `LyingCommitmentEvidenceProto`) |

Fields of the other form are absent.

The close-block system deploy of a block that records a committee handoff carries `handoffRecord`: the new committee, and the commitments of the blocks in which a quorum of the committee before it handed it off, with their proofs (base64 protobuf `HandoffRecordProto`). A close-block system deploy of any other block carries no fields.

| Status | Condition |
|--------|-----------|
| `200` | Trace report returned |
| `400` | `blockHash` query parameter is missing, empty, or contains non-hex characters; or node is not read-only (`invalid_query_parameter`, `invalid_hash`, `readonly_node_required`) |
| `404` | Specified block not found (`block_not_found`) |
| `422` | The block carries a deploy whose phlo limit is above `maxPhloLimit`, so it is not replayed. Genesis is exempt |
| `500` | Node-side failure (`replay_failure`, `kv_store_error`, `lock_error`, `unknown_error`) |
| `501` | The block is a protocol 7 block other than genesis. A protocol 7 block does not execute its own deploys: a later block applies them, so the node has no replay report for the block. The node does not retry the report |

**Event counts.** The order of parallel Rholang branches depends on thread scheduling. A persistent receive, for example a contract, that fires at once is installed again, and the report then contains a second, identical `consume` event. Two reports of the same block can therefore differ in the number of `consume` and `produce` events. The `COMM` events and the post-state are always the same. To compare two reports, compare their `COMM` events.

#### Block report capture metrics

The node exports these metrics on `/metrics` of the HTTP API port.

| Metric | Type | Meaning |
|---|---|---|
| `block_report_capture_stored` | counter | Validated blocks whose events the node kept |
| `block_report_capture_used` | counter | Reports built from kept events |
| `block_report_capture_rejected` | counter | Kept events that the node did not use (decode failure or different post-state); the node replayed the block |
| `block_report_capture_evicted` | counter | Kept events removed before finalization because the buffer reached its block or byte limit |
| `block_report_capture_skipped` | counter | Validated blocks whose events the node did not keep: label `reason` is `oversized` (the encoded report is larger than the byte limit of the buffer), `capture_backlog` (four captures were in progress), or `trace_oversized` (the collected events reached 256 MiB) |
| `block_report_capture_buffered`, `block_report_capture_buffered_bytes` | gauge | Blocks and bytes in the buffer |
| `block_report_capture_encode_seconds` | histogram | Time to encode the kept events of one block |
| `block_report_capture_verify_match` | counter | Comparisons with equivalent reports (`api-server.report-capture-verify-every`) |
| `block_report_capture_verify_repeated_install` | counter | Of these, comparisons that differ only in repeated `consume` or `produce` events |
| `block_report_capture_verify_mismatch` | counter | Comparisons with different reports; the node logs the difference |
| `block_report_capture_verify_failed` | counter | Comparisons where the second replay failed |
| `block_report_capture_verify_skipped` | counter | Comparisons that the node did not do because the pre-state of the block was pruned or not available |

---

### High-Level Query Endpoints

Convenience endpoints wrapping exploratory deploy or genesis config. Unless noted, **read-only nodes only**.

Balance, registry, validators, validator, epoch rewards and estimate cost take an optional `block_hash`: a full 64-char hex block hash, or a hex prefix of at least 6 characters. Without it, they use the last finalized block (LFB). The node resolves the target before it takes exploratory capacity, so a target error answers before `observer_busy`. The response `blockHash` is the full hash of the block the query ran against.

#### `GET /api/balance/{address}`

Vault balance for a wallet address.

| Parameter | Location | Required | Description |
|-----------|----------|----------|-------------|
| `address` | path | yes | REV wallet address (Base58-encoded, starts with `1111`) |
| `block_hash` | query | no | Full block hash or a hex prefix of at least 6 characters (defaults to LFB) |

```bash
curl http://localhost:40453/api/balance/11112BpS5mG8...
```

```json
{"address": "11112BpS5mG8...", "balance": "1000000", "blockNumber": 42, "blockHash": "3bfdf56f..."}
```

| Status | Condition |
|--------|-----------|
| `200` | Balance returned |
| `400` | Invalid block hash or node is not read-only (`invalid_hash`, `readonly_node_required`) |
| `404` | No block matches the hash or prefix (`block_not_found`) |
| `410` | The retention sweep deleted the block (`block_pruned`) or its state (`pruned_state`) |
| `422` | Exploratory deploy execution failed (`rholang_execution_error`, `out_of_phlogistons`, `nesting_limit_exceeded`) |
| `500` | Node-side failure (`interpreter_internal_error`) |
| `503` | The block's body is not held yet (`block_unavailable`), or exploratory capacity is occupied (`observer_busy`) |

#### `GET /api/registry/{uri}`

Registry lookup. Returns the registered data unwrapped from the registry's `(true, data)` tuple.

| Parameter | Location | Required | Description |
|-----------|----------|----------|-------------|
| `uri` | path | yes | Registry URI (e.g. `rho:id:abc...`) |
| `block_hash` | query | no | Full block hash or a hex prefix of at least 6 characters (defaults to LFB) |

```bash
curl http://localhost:40453/api/registry/rho:id:abc...
```

```json
{"uri": "rho:id:abc...", "data": [<RhoExpr>], "blockNumber": 42, "blockHash": "3bfdf56f..."}
```

| Status | Condition |
|--------|-----------|
| `200` | Data returned |
| `400` | Invalid block hash or node is not read-only (`invalid_hash`, `readonly_node_required`) |
| `404` | No block matches the hash or prefix (`block_not_found`) |
| `410` | The retention sweep deleted the block (`block_pruned`) or its state (`pruned_state`) |
| `422` | Exploratory deploy execution failed (`rholang_execution_error`, `out_of_phlogistons`, `nesting_limit_exceeded`) |
| `500` | Node-side failure (`interpreter_internal_error`) |
| `503` | The block's body is not held yet (`block_unavailable`), or exploratory capacity is occupied (`observer_busy`) |

#### `GET /api/validators`

Active validator set from the PoS contract (`getBonds`).

| Parameter | Location | Required | Description |
|-----------|----------|----------|-------------|
| `block_hash` | query | no | Full block hash or a hex prefix of at least 6 characters (defaults to LFB) |

```bash
curl http://localhost:40453/api/validators
```

```json
{
  "validators": [
    {"publicKey": "04837a4cff...", "stake": "1000"},
    {"publicKey": "04fa70d7be...", "stake": "1000"},
    {"publicKey": "0457febafc...", "stake": "1000"}
  ],
  "totalStake": "3000",
  "blockNumber": 30,
  "blockHash": "6bb5892d..."
}
```

| Status | Condition |
|--------|-----------|
| `200` | Validator set returned |
| `400` | Invalid block hash or node is not read-only (`invalid_hash`, `readonly_node_required`) |
| `404` | No block matches the hash or prefix (`block_not_found`) |
| `410` | The retention sweep deleted the block (`block_pruned`) or its state (`pruned_state`) |
| `422` | Exploratory deploy execution failed (`rholang_execution_error`) |
| `500` | Node-side failure (`interpreter_internal_error`) |
| `503` | The block's body is not held yet (`block_unavailable`), or exploratory capacity is occupied (`observer_busy`) |

#### `GET /api/validator/{pubkey}`

Status of a specific validator — whether bonded and current stake. Queries the PoS contract (`getBonds`).

| Parameter | Location | Required | Description |
|-----------|----------|----------|-------------|
| `pubkey` | path | yes | Validator secp256k1 public key as a 65-byte uncompressed hex string |
| `block_hash` | query | no | Full block hash or a hex prefix of at least 6 characters (defaults to LFB) |

```bash
curl http://localhost:40453/api/validator/04837a4cff...
```

Bonded validator:
```json
{"publicKey": "04837a4cff...", "isBonded": true, "stake": "1000", "blockNumber": 4, "blockHash": "7701282c..."}
```

Unknown key:
```json
{"publicKey": "04aaaa...", "isBonded": false, "stake": null, "blockNumber": 4, "blockHash": "7701282c..."}
```

| Status | Condition |
|--------|-----------|
| `200` | Status returned |
| `400` | Invalid public key or block hash (`illegal_argument`, `invalid_hash`, `readonly_node_required`) |
| `404` | No block matches the hash or prefix (`block_not_found`) |
| `410` | The retention sweep deleted the block (`block_pruned`) or its state (`pruned_state`) |
| `422` | Exploratory deploy execution failed (`rholang_execution_error`) |
| `500` | Node-side failure (`interpreter_internal_error`) |
| `503` | The block's body is not held yet (`block_unavailable`), or exploratory capacity is occupied (`observer_busy`) |

#### `GET /api/bond-status/{pubkey}`

Check if a public key is bonded. Uses `BlockAPI::bond_status` directly — **available on all node types**, no exploratory deploy required.

| Parameter | Location | Required | Description |
|-----------|----------|----------|-------------|
| `pubkey` | path | yes | Validator secp256k1 public key as a 65-byte uncompressed hex string |

```bash
curl http://localhost:40403/api/bond-status/04837a4cff...
```

```json
{"publicKey": "04837a4cff...", "isBonded": true}
```

| Status | Condition |
|--------|-----------|
| `200` | Status returned |
| `400` | Invalid public key format (`illegal_argument`) |
| `500` | Node-side failure (`runtime_error`) |

#### `GET /api/epoch`

Current epoch info. Uses the epoch length and quarantine length adopted from the PoS contract at startup. No exploratory deploy runs per request. **Available on all node types.**

| Parameter | Location | Required | Description |
|-----------|----------|----------|-------------|
| `block_hash` | query | no | Block hash to derive epoch from (defaults to LFB) |

```bash
curl http://localhost:40403/api/epoch
```

```json
{
  "currentEpoch": 3,
  "epochLength": 10,
  "quarantineLength": 10,
  "blocksUntilNextEpoch": 10,
  "lastFinalizedBlockNumber": 30,
  "blockHash": "6bb5892d..."
}
```

| Status | Condition |
|--------|-----------|
| `200` | Epoch info returned |
| `400` | Invalid block hash (`invalid_hash`) |
| `404` | Specified block not found (`block_not_found`) |
| `500` | Node-side failure (`runtime_error`) |

#### `GET /api/epoch/rewards`

Current epoch rewards from the PoS contract (`getCurrentEpochRewards`). Returns a map of validator public keys to their accumulated rewards.

If the node is desynced from the network, the Rholang execution may fail with an arithmetic error (e.g. overflow in reward calculation). This returns `422 rholang_execution_error`, not `400`.

| Parameter | Location | Required | Description |
|-----------|----------|----------|-------------|
| `block_hash` | query | no | Full block hash or a hex prefix of at least 6 characters (defaults to LFB) |

```bash
curl http://localhost:40453/api/epoch/rewards
```

```json
{
  "rewards": {
    "ExprMap": {
      "data": {
        "04837a4cff...": {"ExprInt": {"data": "0"}},
        "04fa70d7be...": {"ExprInt": {"data": "0"}}
      }
    }
  },
  "blockNumber": 3,
  "blockHash": "2ee3df7f..."
}
```

| Status | Condition |
|--------|-----------|
| `200` | Rewards returned |
| `400` | Invalid block hash or node is not read-only (`invalid_hash`, `readonly_node_required`) |
| `404` | No block matches the hash or prefix (`block_not_found`) |
| `410` | The retention sweep deleted the block (`block_pruned`) or its state (`pruned_state`) |
| `422` | Execution failed, e.g. arithmetic overflow due to node desync (`rholang_execution_error`) |
| `500` | Node-side failure (`interpreter_internal_error`) |
| `503` | The block's body is not held yet (`block_unavailable`), or exploratory capacity is occupied (`observer_busy`) |

#### `POST /api/estimate-cost`

Estimate phlogiston cost of Rholang code without committing. Runs exploratory deploy and returns its cost and charges. Use `charges` as the deploy's `phloLimit`, with some margin: a deploy runs out of phlo when its charges exceed the limit, and refunds are settled only after evaluation. Charges vary slightly between runs, because what a search costs depends on the order in which concurrent branches run.

**Request body:**

| Field | Type | Required | Description |
|-------|------|----------|-------------|
| `term` | string | yes | Rholang source code |
| `deployer` | string | no | Hex-encoded 65-byte uncompressed secp256k1 public key (`04`-prefixed). For identity-dependent terms such as REV vault transfers, pass the deployer public key; without it the term executes under an ephemeral identity and the returned cost can be significantly lower than the real deploy cost. |

| Parameter | Location | Required | Description |
|-----------|----------|----------|-------------|
| `block_hash` | query | no | Full block hash or a hex prefix of at least 6 characters (defaults to LFB) |

```bash
curl -X POST http://localhost:40453/api/estimate-cost \
  -H 'Content-Type: application/json' \
  -d '{"term": "new ret in { ret!(42) }", "deployer": "04..."}'
```

```json
{"cost": 204, "charges": 296, "blockNumber": 3, "blockHash": "2ee3df7f...", "deployerIdentity": "provided"}
```

**Response fields:**

| Field | Type | Description |
|-------|------|-------------|
| `cost` | number | Estimated phlogiston (gas) cost: what the deploy is billed |
| `charges` | number | Phlogiston the deploy charges before its refunds settle: what its `phloLimit` must cover |
| `blockNumber` | number | Block number the estimate ran against |
| `blockHash` | string | Block hash the estimate ran against |
| `deployerIdentity` | string | Which identity produced the estimate: `"provided"` (the caller-supplied `deployer` key was used) or `"ephemeral"` (no `deployer` was passed, so the term ran under a process-wide random key). `"ephemeral"` may significantly underestimate the real deploy cost for identity-dependent terms |

| Status | Condition |
|--------|-----------|
| `200` | Cost estimated |
 | `400` | Malformed body, invalid Rholang, invalid block hash, invalid deployer key, or node is not read-only (`invalid_request_body`, `illegal_argument`, `rholang_bad_term`, `invalid_hash`, `readonly_node_required`) |
| `415` | Unsupported content type (`invalid_request_body`) |
| `404` | No block matches the hash or prefix (`block_not_found`) |
| `410` | The retention sweep deleted the block (`block_pruned`) or its state (`pruned_state`) |
| `422` | Invalid JSON field type or value, or execution failure (`invalid_request_body`, `rholang_execution_error`, `out_of_phlogistons`, `nesting_limit_exceeded`) |
| `500` | Node-side failure (`interpreter_internal_error`) |
| `503` | The block's body is not held yet (`block_unavailable`), or exploratory capacity is occupied (`observer_busy`) |

---

### Admin API (port 40405)

#### `POST /api/propose`

Propose a new block containing pending deploys. Validator nodes only.

**Parameters:** None

```bash
curl -X POST http://localhost:40405/api/propose
```

| Status | Condition |
|--------|-----------|
| `200` | Propose result message (success block hash) |
| `400` | Read-only node (`readonly_node_required`) |
| `409` | No new deploys to propose (`no_new_deploys`) |
| `409` | Propose refused in the current state (`validator_not_bonded`, `not_enough_new_blocks`, `too_far_ahead_of_finalized`) |
| `409` | This key has a block its signing record does not hold (`not_ready`, reason `foreign_signer`) |
| `500` | Node-side propose failure (`unknown_error`, `replay_failure`) |
| `503` | Propose refused until the node catches up (`missing_block`, `floor_distance_hold`) |
| `503` | The node may not sign a block yet (`not_ready`, reason `history_incomplete`, `behind_network`, `own_block_pending` or `recovering`) |

### Local mempool operator API

Set `api-server.mempool-admin-socket` in the HOCON configuration to an absolute Unix socket path in a private directory. The `run --api-mempool-admin-socket <path>` flag overrides that setting.
The socket is disabled by default. If the configured socket cannot bind, node startup fails. When enabled, the node creates the socket with mode `0600` and keeps a sibling `.lock` file to coordinate restarts. It reclaims a stale socket after an unclean exit. The endpoint is available only on that socket.

`POST /admin/deploys/{id}/evict` accepts a hex-encoded deploy ID and a JSON body with a non-empty `reason`.
The operation removes a fresh local mempool entry. The local node refuses the same signed deploy until its
block-height validity window closes. A proposal already in progress can still include it, and a peer block that
includes it still goes through normal validation.

| Status | Outcome |
|--------|---------|
| `200` | `removed` or `already_evicted` |
| `400` | Invalid deploy ID or reason |
| `404` | `not_found` |
| `409` | `already_included` |
| `503` | Casper is not ready |

The same private socket accepts `POST /admin/deploys/{id}/evict-owned` with `reason` and `ownership_proof` (64 hexadecimal digits). The validator compares the receipt with the one persisted when the live deploy first entered its local pool. A duplicate submission preserves the original receipt. An unrelated receipt or an existing unowned admission returns HTTP 409 with `ownership_mismatch`. The operator can retry a successful removal with its original receipt. [Queue monitor contract](deploy-queue.md#monitor-activity)


---

## gRPC API

### DeployService (port 40401)

| Method | Request | Response | Description |
|--------|---------|----------|-------------|
| `doDeploy` | `DeployDataProto` | `DeployResponse` | Submit a signed deploy to a validator in the last finalized block's committee. Validates phlo price, shard ID, signature, expiration. Triggers auto-propose if enabled |
| `getBlock` | `BlockQuery` | `BlockResponse` | Get block by hash. Returns `BlockInfo` (header + deploys). Transfers enriched on readonly |
| `getBlocks` | `BlocksQuery` | `stream BlockInfoResponse` | Get recent blocks by depth. Streaming. Returns `LightBlockInfo` (headers only) |
| `showMainChain` | `BlocksQuery` | `stream BlockInfoResponse` | Walk the main chain path from tip. Streaming. Returns `LightBlockInfo` |
| `getBlocksByHeights` | `BlocksQueryByHeight` | `stream BlockInfoResponse` | Get blocks in a height range. Streaming. Clamped by `api_max_blocks_limit` |
| `lastFinalizedBlock` | `LastFinalizedBlockQuery` | `LastFinalizedBlockResponse` | Get the last finalized block. Returns full `BlockInfo` with deploys |
| `isFinalized` | `IsFinalizedQuery` | `IsFinalizedResponse` | Check if a block is finalized. Returns bool |
| `findDeploy` | `FindDeployQuery` | `FindDeployResponse` | Find block containing a deploy. Retries up to 80x with 100ms intervals while deploy propagates through DAG |
| `deployFinalizationStatus` | `DeployFinalizationStatusQuery` | `DeployFinalizationStatusResponse` | Query the canonical-state finalization status of a deploy by its signature. Prefer this over `isFinalized` — a block can finalize while some of its deploys' effects are dropped during merge. The query optionally carries the saved signed `deploy` ([#1103](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1103)): a sig the node has never observed is then reconciled against the floor of the adopted last finalized block, and the response names that basis (`basisBlockHash` / `basisBlockHeight`). `Expired` answers only when the deploy is proven unable to execute. HTTP: `GET /api/deploy-finalization-status/{sig}`, `POST /api/deploy-finalization-status` |
| `getDataAtName` | `DataAtNameByBlockQuery` | `RhoDataResponse` | Query data at a Rholang name in a specific block's post-state. Takes `Par` + block hash + `usePreStateHash` |
| `listenForContinuationAtName` | `ContinuationAtNameQuery` | `ContinuationAtNameResponse` | Find processes waiting to receive on given channel names. Returns matching patterns and continuation bodies |
| `exploratoryDeploy` | `ExploratoryDeployQuery` | `ExploratoryDeployResponse` | Execute Rholang read-only. No block created, no phlo consumed. Returns result `Par`s, block context, and cost. Readonly only |
| `bondStatus` | `BondStatusQuery` | `BondStatusResponse` | Check if a public key is bonded. Validates that the key is a 65-byte uncompressed secp256k1 point; returns error on invalid input. HTTP: `GET /api/bond-status/{pubkey}` |
| `previewPrivateNames` | `PrivateNamePreviewQuery` | `PrivateNamePreviewResponse` | Generate unforgeable names from deployer key + timestamp + validAfterBlockNumber. Allows clients to compute signatures over names before deploying. Max 1024 names |
| `getEventByHash` | `ReportQuery` | `EventInfoResponse` | Get full block execution trace — every COMM/produce/consume event per deploy and system deploy, from block hash + `forceReplay` flag. Used for debugging and auditing. A protocol 7 block other than genesis has no report, so the reply is the `error` arm (HTTP `501`) |
| `visualizeDag` | `VisualizeDagQuery` | `stream VisualizeBlocksResponse` | DAG visualization in DOT format. Takes depth + startBlockNumber + showJustificationLines |
| `machineVerifiableDag` | `MachineVerifyQuery` | `MachineVerifyResponse` | Machine-parseable DAG representation |
| `status` | `google.protobuf.Empty` | `StatusResponse` | Node status — version, address, peers, network, native token metadata, LFB number, isValidator, isReadOnly, isReady, epoch |
| `getPendingDeploys` | `PendingDeploysQuery` | `PendingDeploysResponse` | Bulk list of the node-local pending-deploy queue (deploy_storage + rejected-recovery buffer), optionally filtered by `deployerPubkey`. Each response contains at most 100 entries. `totalAvailable` reports the pre-cap count. Observers always answer empty. HTTP: `GET /api/pending-deploys` |

### ProposeService (port 40402)

| Method | Request | Response | Description |
|--------|---------|----------|-------------|
| `propose` | `ProposeQuery` | `ProposeResponse` | Propose a new block. `isAsync`: if true returns immediately, otherwise waits for result. Validator only |
| `proposeResult` | `ProposeResultQuery` | `ProposeResultResponse` | Get latest propose result. Blocks until current proposal completes if one is in progress |

Proto definitions: `models/src/main/protobuf/DeployServiceV1.proto`, `ProposeServiceV1.proto`, `DeployServiceCommon.proto`.

---

## Transfer Behavior

| Node type | `transfers` on deploy responses | `TransfersAvailable` WebSocket event |
|-----------|--------------------------------|--------------------------------------|
| **Readonly** | Populated array; `null` for a block below the report window while another replay runs | Emitted after block report cache warming |
| **Validator** | `null` (omitted) | Not emitted |

`null` means transfers are unavailable: block replay requires readonly mode, and a readonly node replays a block below `api-server.report-cache-retention-blocks` (default 1000 heights) only while no other replay runs. Over gRPC, `transfers_available` is `false` in the same cases. An empty array `[]` means the deploy had no transfers. Transfer amounts are exact decimal strings, see [64-bit integers and token amounts](#64-bit-integers-and-token-amounts).

A read-only node with `api-server.report-capture-in-validation = true` (the default) and `api-server.enable-reporting = true` builds the report of a finalized block from the events of its validation replay. It does not replay the block a second time, so transfers are usually available sooner after finalization. The node keeps the events of at most 512 blocks and at most 1 GiB. It collects events for at most four blocks at the same time, and at most 256 MiB of events, in serialized size, for each block. When no capture is free, or when a block has more events, the node continues the validation without the collection. When the node has no kept events for a block, for example after a restart or when a limit applied, it replays the block as before.

---

## View Parameters

| Endpoint type | Default | Opt-in |
|---|---|---|
| Single item (`/block/{hash}`, `/last-finalized-block`, `/deploy/{id}`) | `full` | `?view=summary` |
| Lists (`/blocks`, `/blocks/{depth}`, `/blocks/{start}/{end}`) | `summary` | `?view=full` |

---

## WebSocket Events

See [websocket-events.md](websocket-events.md) for the full event catalog, payload format, and startup replay behavior.

```bash
wscat -c ws://localhost:40403/ws/events
```
