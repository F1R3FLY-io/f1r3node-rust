# Tracing in Tests

## Casper, comm, and block-storage Tests

All test suites in these crates initialize tracing via `init_logger()`, which delegates to `shared::rust::tracing_init::init_for_tests()`. The default filter is **`warn`** — `tracing::info!` and `tracing::debug!` calls are silent unless overridden.

To see tracing output, set `RUST_LOG`:

```bash
# All info-level output
RUST_LOG=info cargo test -p casper --release --test mod -- my_test --nocapture

# Targeted (less noise)
RUST_LOG=casper=info cargo test -p casper --release --test mod -- my_test --nocapture

# Debug level for a specific module
RUST_LOG=casper::rust::rholang=debug cargo test -p casper --release --test mod -- my_test --nocapture

# Enable mem-profile samples
RUST_LOG="warn,f1r3fly.casper.mem_profile=debug" cargo test -p casper --release --test mod -- my_test --nocapture
```

The `--nocapture` flag is required — without it, cargo captures stderr and the tracing output is hidden.

## Rholang Tests

Rholang tests do not call `init_logger()`. To enable tracing in a rholang test, call the shared helper at the top of the test function:

```rust
shared::rust::tracing_init::init_for_tests();
```

Then run with `RUST_LOG=info` or any `EnvFilter` expression.

## Common Gotchas

- **Release mode does NOT strip tracing** — the `tracing` crate in `Cargo.toml` has no `max_level_*` features set, so all levels compile in
- **`init_for_tests()` is idempotent** — subsequent calls within the same test process are no-ops; no panic on double-init
- **JSON format** — `init_for_tests()` uses JSON format. Log lines look like `{"timestamp":"...","level":"WARN","message":"..."}`, not plain text

## Tracing Rholang Execution via Block Report

`RUST_LOG` shows what the runtime did. It does *not* show what happened inside the tuplespace — which produces matched which consumes, which sends were orphaned, which contracts received messages. For that, use the block report API.

When a deploy reports `success: true` but the expected effect didn't materialize (a continuation never fires, a balance didn't change, a `deployId` channel returns empty), the block report is the canonical way to inspect what actually happened.

### API

gRPC: `getEventByHash` (`ReportQuery` / `EventInfoResponse`)
HTTP: `POST /api/trace`

```json
{
  "blockHash": "<hex>",
  "forceReplay": true
}
```

Returns the full event log for the block: every produce, consume, and COMM event for every deploy and system deploy, with channel hashes, random states, and originating deploy ID. Read-only nodes serve this endpoint; validator nodes do not.

An offered deploy (protocol 6) reports the events of its user run in a USER batch, as a dev user deploy does. Its entry also carries the receipt of its entry in the block record: the outcome, the COMM phlo, the phlo of the stored bytes, the event count and the block hash (DR-70). The cost settlement replaces the PRECHARGE and REFUND batches of dev, so they do not appear.

**Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.3 and 10; review F11).** The entry carries the receipt of the record entry; the committed native cost evidence and the settlement receipt retire with the evidence-bearing body. Restore the replaced paragraph: `git show 14b867d52:docs/testing-tracing.md | sed -n '61,61p'`.

See [node API reference](node/api-reference.md) for the full schema.

### Detecting orphan sends

The signature of an orphan send (a send whose receiver was never installed):

- A `produce` event on channel hash X
- No `comm` event whose `produces` include that produce's `random_state`

A short Python correlation against the trace JSON:

```python
def find_orphan_produces(trace):
    # random_state is unique per produce in normal execution. Deterministic replay
    # of identical inputs can repeat it, and then one orphan can hide another.
    comm_consumed = set()
    for evt in trace["events"]:
        if evt["type"] == "comm":
            for p in evt["produces"]:
                comm_consumed.add(p["random_state"])
    return [
        evt for evt in trace["events"]
        if evt["type"] == "produce"
        and evt["random_state"] not in comm_consumed
    ]
```

For multi-hop call chains (A -> B -> C -> D), follow the response channels: each `for` waits on a specific channel hash, which can be correlated against produces by hash. Channel hashes are Blake2b prefixes — you'll need to map them back to source by replaying the contract's structure.

### Limitations

This is a manual workflow today: trace dumps are several MB of JSON and require correlation scripts. There is no first-class "show me the orphan sends in this block" tool.
