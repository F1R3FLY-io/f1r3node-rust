# Cost Model

This reference describes the protocol 1 phlogiston contract on `dev`.
See [Execution and Resource Authorization](../execution-and-resource-authorization.md) for completion boundaries, concurrency levels, and the historical PR #216 token proposal. The [CbC Casper binding](../casper/execution-and-resource-authorization.md) records the Casper decisions on the cost fields.

[D-12](../casper/design/decision-ledger/12-deploy-cost-limits.md#decision-2026-09-16) preserves `phloLimit` and `phloPrice`.
Token accounting requires separate approval and does not replace those fields under the recorded decision.
Economic cost units alone do not establish CPU-time, memory, or elapsed-time bounds.

Every Rholang operation consumes phlogiston (gas). Deploys specify a `phlo_limit` and `phlo_price`. The runtime charges costs as it executes. If the limit is exhausted, execution halts with `OutOfPhlogistonsError`. The shard caps `phlo_limit` at `max-phlo-limit`, a genesis parameter: admission refuses a deploy above it, and a block carrying one is invalid.

## Charging Mechanism

```
Total Phlo Charge = phlo_limit * phlo_price
Refund = (phlo_limit - cost_used) * phlo_price
```

The deployer pays for the full limit upfront. Unused phlogiston is refunded after execution.

Default limits (from `construct_deploy.rs`):
- Standard deploy: 90,000
- Full deploy: 1,000,000

## Execution Bounds and Size-Dependent Charges

These bounds and charges were added on `dev` in November 2026. Each one changes replay results, so all validators of a shard need the same version.

| Bound or charge | Rule | Source |
|---|---|---|
| Phlo limit cap | A deploy may not declare a `phlo_limit` above the genesis parameter `max-phlo-limit` (default 20,000,000). Admission refuses such a deploy. A block that carries one is invalid (`ExcessivePhloLimit`), and the verdict is not slashable. `/api/status` reports `maxPhloLimit`. | PR #1081 |
| Nesting limits | Terms and values nested deeper than 128 levels are refused. Evaluation depth is bounded at 256. The error is `NestingLimitExceeded`, and the HTTP API reports 422 `nesting_limit_exceeded`. | PR #1091 |
| Match step budget | Each match runs under a step budget of 4,096 plus 16 for each byte of the target. | PR #1092 |
| Match steps | `match` and `matches` cost one phlo for each match step. Running out fails the deploy as out of phlo. | PR #1094 |
| Copied bytes | Variable reads and COMMs cost one phlo for each 32 bytes they copy. | PR #1094 |
| Collections | Collection evaluation costs 10 phlo for each element. | PR #1094 |
| Byte arrays and strings | Byte-array `++` is charged by the lengths of both operands. String `<` and `>` are charged by the shorter length. | PR #1094 |
| Searches | Before it searches, each send and receive pays `3 * candidates + ceil(bytes / 3)`. The bytes cover every datum and pattern pair it could try, and a `where` guard for each candidate. Sizes are measured once, when the datum or continuation is stored. A play search outside a charging scope fails. | PR #1173 |

### Validator-Work Bound

The rejection search of the merge is validator work, not a deploy charge. Conflict groups of up to 16 branches are searched exhaustively, and larger groups are resolved greedily. Branches are grouped only through the number cells on which a rejection is possible. This bound can change merge results (PR #1174).

### Protocol 7 Differences

On `ca-canary`, the cost-accounted protocol charges one phlo for each COMM surface and prices other work by its own cost schedule. Two rules differ from this page:

- Protocol 7 envelopes and the block close do not pay for RSpace searches. This is an interim selection (FX-20 decisions D5 and D6, recorded by PR #1211). Search charges for envelopes and the close remain open until step B6.
- The close is recorded, not charged, in the first release.

The [Casper binding](../casper/execution-and-resource-authorization.md#accounting-versus-resource-protection) compares the two protocols.

## Cost Table: Arithmetic

| Operation | Cost | Notes |
|-----------|------|-------|
| Addition (`+`) | 3 | Int, String |
| Subtraction (`-`) | 3 | Int |
| Multiplication (`*`) | 9 | Int |
| Division (`/`) | 9 | Int |
| Modulo (`%`) | 9 | Int |
| Boolean AND | 2 | |
| Boolean OR | 2 | |
| Comparison (`<`, `>`, etc.) | 3 | |

## Cost Table: BigInt (Size-Proportional)

Costs scale with operand byte length. `a_len` and `b_len` are the byte lengths of the two operands.

| Operation | Formula | Minimum |
|-----------|---------|---------|
| Addition | `max(a_len, b_len) + 1` | 3 |
| Subtraction | `max(a_len, b_len) + 1` | 3 |
| Multiplication | `a_len * b_len` | 9 |
| Division | `a_len * b_len` | 9 |
| Modulo | `a_len * b_len` | 9 |
| Negation | `len` | 1 |
| Comparison | `max(a_len, b_len)` | 3 |

This means multiplying two 100-byte BigInts costs 10,000 phlogiston. Gas is the rate limiter for large operands.

## Cost Table: BigRat (Rational)

Costs account for cross-multiplication and GCD normalization. `na`, `da`, `nb`, `db` are byte lengths of numerator/denominator pairs.

| Operation | Formula | Minimum |
|-----------|---------|---------|
| Addition | `4 * max_len^2 + max_len` | 3 |
| Subtraction | `4 * max_len^2 + max_len` | 3 |
| Multiplication | `na*nb + da*db + max_len` | 9 |
| Division | `na*db + da*nb + max_len` | 9 |
| Negation | `num_len` | 1 |
| Comparison | `max(na*db, nb*da)` | 3 |

Where `max_len = max(na, da, nb, db)`.

## Cost Table: Collections

| Operation | Cost |
|-----------|------|
| Map/Set lookup (`get`, `contains`) | 3 |
| Map/Set add | 3 |
| Map/Set remove | 3 |
| Set/Map diff | 3 * num_elements |
| Set/Map union | 3 * num_elements |

## Cost Table: String and Bytes

| Operation | Cost |
|-----------|------|
| String concatenation (`++`) | `len(a) + len(b)` |
| ByteArray append | `log10(len(left))` |
| List append (`++`) | `len(right)` |
| String interpolation (`%%`) | `str_len * map_size` |
| Slice | `to` index value |
| Take | `to` count value |
| hexToBytes | `len(hex_string)` |
| bytesToHex | `len(byte_array)` |
| toList | collection size |
| Parsing | `len(source)` in bytes |
| toByteArray | protobuf encoded size |

## Cost Table: Evaluation

| Operation | Cost |
|-----------|------|
| Method call | 10 |
| Operator call | 10 |
| Variable evaluation | 10 |
| `nth` | 10 |
| `keys` | 10 |
| `length` | 10 |
| `size` | collection size |
| Send evaluation | 11 |
| Receive evaluation | 11 |
| Channel evaluation | 11 |
| `new` binding | 2 per binding + 10 base |
| Match evaluation | 12 |

## Cost Table: Storage (RSpace)

Storage costs are proportional to protobuf-encoded sizes.

| Operation | Formula |
|-----------|---------|
| Produce (send) | `encoded_size(channel) + encoded_size(data)` |
| Consume (receive) | `sum(encoded_size(channels)) + sum(encoded_size(patterns)) + encoded_size(continuation)` |
| Event storage | `32 + (channels * 32)` bytes |
| Comm event | `event_storage(channels) + event_storage(1) * channels` |

## Equality Cost

```
equality_check_cost(x, y) = min(encoded_len(x), encoded_len(y))
```

Equality is bounded by the smaller operand since the comparison can short-circuit.

## Cost Optimization Tips

1. **Avoid large BigInt multiplication** -- cost is quadratic: `a_len * b_len`
2. **Use `fastUnsafeGet` for TreeHashMap** when you know the key exists -- avoids the existence check
3. **Minimize string interpolation on large maps** -- cost is `str_len * map_size`
4. **Prefer peek (`<<-`) over consume+resend** for read-only access -- saves storage costs
5. **Keep deploys focused** -- unused phlogiston is refunded, but overly broad deploys waste resources
6. **Use smaller phlo limits** when testing -- start with 90,000 and increase as needed

## Phlogiston Errors

When phlogiston is exhausted:
- Execution halts immediately
- All state changes from the current deploy are rolled back
- The `OutOfPhlogistonsError` is recorded in the deploy result
- The deployer is charged for the full `phlo_limit * phlo_price`

Two errors are charged for the work done instead of the full limit: an unknown URN in `new` (`UnknownUrnError`, reported as a 422 execution error) and a non-Boolean `if` condition. Parallel errors that are all of these two kinds are charged the same way. Any other error keeps the full-limit charge (PR #1129).

To diagnose: check the deploy result's `cost` field to see how much was consumed before the error.

## Guard qualification

For the [integration comparison](../plans/f1r3lang-integration.md), select expected behavior by active protocol.
Check captured variables and nested collections with recording enabled and disabled.
Preserve the legacy reference root. Evaluate receive guards and match guards separately.

Record the allowed stack positions, including expressions and signed terms.
State whether the static estimate bounds a guarded receive. When it cannot, identify the runtime limit.
The proposed accounting rule separates matching work from one seal charge per applicable guard arrival.
Record the decision and activation point before changing charges.
