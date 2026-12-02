# Deploy Queue Client API

A deploy queue runs next to one validator and serves that validator's client ports. A client sends deploys and
reads their status as it would from the node. The queue holds each deploy and releases it as fast as the
validator takes deploys into its blocks. How the queue decides is in the
[deploy-queue README](../../deploy-queue/README.md).

| Port | Protocol | Served by the queue | Sent on to the node |
|------|----------|---------------------|---------------------|
| 40401 | gRPC | `DeployService.doDeploy`, `DeployService.deployFinalizationStatus` for a held deploy, `deployqueue.v1.DeployQueue.watchDeploys` | Every other `DeployService` call |
| 40403 | HTTP | `POST /api/deploy/offered`, `POST /api/v1/deploy/offered`, `GET /api/deploy-finalization-status/{sig}`, `GET /ws/deploys`, `GET /ws/events`, `GET /queue/status`, `GET /queue/metrics` | Every other path |

**Changed by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's ruling of 2026-11-29).** The queue no longer serves the retired body-only routes `POST /api/deploy` and `POST /api/v1/deploy`. Restore the replaced row: `git show 14b867d52:docs/node/deploy-queue.md | sed -n '11,11p'`.

A queue fronts a validator only. Each time it connects to its node it reads
[`GET /api/status`](api-reference.md#get-apistatus), and it stops with an error when the node is read-only
(`isReadOnly`) or has no validator key (`isValidator`). A validator that is not bonded creates no blocks, so its
queue refuses deploys with `deploy_queue_full` once a citable depth passes without one.

## Submitting a deploy

The request is the node's [`POST /api/deploy/offered`](api-reference.md#post-apideployoffered) body, or a gRPC
`doDeploy` message in the offered-funded authorization format. A success answers the deploy ID as the node does.
The deploy ID is the 32-byte envelope identity of the offer. The queue stores the canonical encoding of the offer
and sends it to the node unchanged.

The node accepts only offered-funded deploys (DR-134), and the queue does the same. The queue decodes and verifies
a body-only deploy on gRPC `doDeploy` as `dev` does. When the deploy verifies, the queue refuses it with the node's
message `new deploys require offered-funded cost accounting` in a gRPC `ServiceError`. When the deploy does not
decode or verify, the answer is the error of the check that failed.

**Changed by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's ruling of 2026-11-29).** The
body-only routes `POST /api/deploy` and `POST /api/v1/deploy` are retired, as on the node: they could only refuse.
Restore the replaced lines: `git show 14b867d52:docs/node/deploy-queue.md | sed -n '25,29p'`.

The queue applies the node's admission rules before it accepts a deploy. The offer must use the offered-funded
format and the canonical encoding, its signatures must verify, and it must target the node's shard. Its
`phloPrice` must be at or above `minPhloPrice`. `validAfterBlockNumber` must name a block in the open window:

- above `latestBlockNumber - deployLifespan`, or the deploy is expired (`deploy_expired`);
- at most `latestBlockNumber + maxParentDepth`, or the deploy is refused (`invalid_deploy_window`).

`phloLimit` must be at most `maxPhloLimit`, or the deploy is refused (`illegal_argument`).

Read `minPhloPrice`, `latestBlockNumber`, `deployLifespan`, `maxParentDepth` and `maxPhloLimit` from
[`GET /api/status`](api-reference.md#get-apistatus).

## Refusals

| `error` | HTTP | gRPC | Cause | Client action |
|---------|------|------|-------|---------------|
| `invalid_request_body`, `illegal_argument`, `deploy_expired`, `invalid_deploy_window` | 400 | `ServiceError` in the response, as the node; `deploy_expired` and `invalid_deploy_window` messages start with their kind | The deploy is not valid | Correct the deploy |
| `duplicate_deploy` | 409 | `ServiceError` | The queue already holds this deploy | Read its status |
| `deploy_queue_full` | 503 + `Retry-After` | `RESOURCE_EXHAUSTED` + `retry-after` metadata | At the validator's intake, the deploys ahead would keep this one out of a block until its window closes, or this deployer holds its full share of the queue | Wait for `Retry-After` seconds, sign the deploy again with a current `validAfterBlockNumber`, then send it |
| `node_unavailable` | 503 + `Retry-After` | `UNAVAILABLE` + `retry-after` metadata | The queue is not connected to its node | Wait and send again |
| `deploy_queue_stopped` | 503 | `UNAVAILABLE` | The queue is shutting down | Send again later |
| `queue_store_error` | 500 | `INTERNAL` | The queue could not store the deploy | Send again later |

A refused deploy is not held. The message of `deploy_queue_full` names its cause: the validator takes fewer
deploys than arrive; the signed deploys the queue holds fill its storage budget (half of its 16 GiB store); the
validator has created no block over a citable depth while the shard moved on; or the
shard (the node is holding its validator back because finality trails the tip, or finality trails the tip by more
than `maxParentDepth` and the queue holds every deploy until it catches up). While its validator creates no block,
the queue takes no deploy, and its `Retry-After` is one citable depth at the shard's pace; a client that cannot
wait sends the deploy to another validator's queue.

The queue does not compile the Rholang term. The node checks it when the queue releases the deploy, and a term
that does not compile ends the deploy `Rejected` with `rholang_bad_term` in its status detail.

The queue does not compare the funding intent of an offer with the node's genesis resource policy. The node
does this check when the queue releases the offer. An offer that the node refuses ends `Rejected`, with the
node's error kind and message in its status detail.

## Deploy status

`GET /api/deploy-finalization-status/{sig}` answers the node's body plus two fields. `{sig}` is the deploy ID in
hex.

```json
{
  "state": "Pending",
  "rejection_count": 0,
  "latest_block_hash": null,
  "queue_state": "queued",
  "detail": null
}
```

| `state` | `queue_state` | Meaning |
|---------|---------------|---------|
| `Pending` | `queued` | Accepted. The deploy waits in the queue. |
| `Pending` | `submitted` | Released. The deploy is in the node's pool. |
| `Pending` | `in-block` | A block carries the deploy. The queue waits for the node's verdict. |
| `Finalized` | `finalized` | The node's verdict. |
| `Failed` | `failed` | The node's verdict. |
| `Expired` | `expired` | The node's verdict, or the window of the deploy closed in the queue. |
| `Rejected` | `rejected` | The node refused the deploy when the queue released it. `detail` holds the node's error kind and message. |

A node never answers `Rejected`. The gRPC status gives it as `DEPLOY_STATE_REJECTED`. Terminal states do not
change. For a deploy the queue does not hold, the queue sends the request on to the node.

## Watching deploys

`GET /ws/deploys?sigs=<hex>,<hex>` opens a WebSocket that sends the current status of each named deploy, then
every change. Each `<hex>` is a deploy ID.

```json
{"deploy_id": "5d1e...", "status": {"state": "Pending", "rejection_count": 0, "latest_block_hash": null, "queue_state": "submitted", "detail": null}}
```

`status` is `null` for a deploy the queue does not hold. gRPC `deployqueue.v1.DeployQueue.watchDeploys` streams
the same transitions and ends when every named deploy is terminal.

## Queue state

`GET /queue/status` answers the queue's counts per state, what it measures of its validator (own blocks, share
of the shard's blocks, intake per height, pool target, latest cap and its source) and of the shard (seconds per
height, backpressure, finality lag), and `finality_hold` with the lag while the queue holds release for finality.
Queued deploys are counted as `ready` (window open, released earliest deadline first), `waiting` (not yet valid:
`validAfterBlockNumber` above the tip) and `closed` (window closed before release); then `submitted`, `in_block`, and the terminal
`finalized`, `failed`, `expired` and `rejected`. A terminal deploy stays held for one lifespan after its verdict,
so its status can still be read. `held` is the sum of all of these. `payload_bytes` is the size of the stored
offers held for undecided deploys, which the storage budget caps.
`GET /queue/metrics` answers Prometheus metrics. `GET /ws/events` relays the node's
[event stream](websocket-events.md).
