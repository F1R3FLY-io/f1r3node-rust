# G-9: which event carries the guard charge record

This log cites no Glossary anchors. The STE Check and the reference
checker were not run.

## Question

On a guarded receive, play writes the guard charge record on the event
that arrived second. Two plays of one deploy can differ in that event.
Meredith's requirement, 25 December: play and replay cannot disagree on a
race.

This record states what the tests show at `second-drop` `73f4d7e35`, with
seal records on. It proposes no change.

## The tests

`rholang/tests/guard_record_carrier_spec.rs` forces the arrival order with
the scheduler and no change to the node:

- a current-thread scheduler runs the send first;
- a multi-thread scheduler with one worker runs the receive first;
- a multi-thread scheduler with eight workers leaves the order to the race.

The programs:

```
new ch in { ch!(5) | for (@r <- ch where r > 2) { @"fired"!(r) } }
new ch in { ch!(1) | ch!(5) | for (@r <- ch where r > 2) { @"fired"!(r) } }
```

Replay does what the node does: rig the log, evaluate, walk the guard
records, add the search charge from the log, check the replay data.

## Results for one datum

| | Log A, send first | Log B, receive first |
| --- | --- | --- |
| Record | on the receive, 14 | on the send, 14 |
| Order of the first two events | send, receive | receive, send |
| Other events | equal | equal |
| Cost of play | 719 | 719 |
| Ledger and root | equal | equal |

Each log was replayed with the send first, with the receive first, and 200
times at eight threads. Each replay accepted the log. Each replay gave the
root, the cost, the COMMs of the ledger and the count of fired bodies of
its play. All replays of one log were equal to each other.

Replay keeps no event log of its own: its checkpoint log is empty. It has
no carrier to compare.

## Results for a datum that fails and a datum that holds

The arrival order changes more than the carrier. It changes what play
charges.

| Play | Records | Cost of play |
| --- | --- | --- |
| both sends, then the receive | receive 28 | 929 |
| the receive, then both sends | send 14, send 14 | 953 |
| one send, the receive, the other send | receive 14, send 14 | 953 |
| the datum that holds, the receive, COMM, then the other datum | receive 14 | 899 |
| the receive, the datum that holds, COMM, then the other datum | send 14 | 899 |

Root, COMMs and fired bodies are equal in all plays. Replay accepted each
of these logs under each scheduler and gave the cost of its own play.

## From the code

- Play writes the record on the arriving event:
  `rspace++/src/rspace/rspace/ops_consume.rs` lines 47 to 61 and
  `rspace++/src/rspace/rspace/ops_produce.rs` lines 57 to 63.
- Replay takes the carrier from the recorded log.
  `rspace++/src/rspace/replay_rspace.rs` line 498, `guard_replay`, reads
  the rigged log and gives it to `guard_walk::walk` at line 536.
  `rspace++/src/rspace/guard_walk.rs` reads `produce.guard_charges` at
  line 302 and `consume.guard_charges` at line 372, in the order of the
  log. The arrival order of replay takes no part.
- `guard_charges` takes no part in the identity of an event.
  `rspace++/src/rspace/trace/event.rs`: a `Produce` is equal and is hashed
  by its `hash` alone (lines 120 to 128); a `Consume` by its channel
  hashes, its `hash` and `persistent` (lines 197 to 210). The field is
  `serde(skip)` at lines 109 and 192. The hashes come from
  `hash_produce` and `hash_consume` in
  `rspace++/src/rspace/hashing/stable_hash_provider.rs`, which do not see
  the field.
- The block message carries the records:
  `models/src/rust/casper/protocol/casper_message.rs` lines 1852 and 1885.

## Follow-ups of 26 December

Meredith's requirement, 25 December: the log records every test, also the
failed ones, and replay charges what the log records. She accepts that two
plays of one deploy can charge differently when a candidate fails.

### The block hash binds the records

- A deploy's leaf is the hash of the whole encoded `ProcessedDeploy`,
  which holds the deploy log with its records:
  `casper/src/rust/util/proto_util.rs` lines 647 to 651,
  `hash_processed_deploy_leaf`. The leaves go into the deploys root at
  line 691 and into the block hash at line 904, `hash_block`.
- Validation computes the hash again: `casper/src/rust/validate.rs` line
  1404, `block_hash`, and line 258, `block_hash_and_signature`.

`casper/tests/guard_record_block_hash_spec.rs` builds a block with one
deploy whose log holds a record on the receive. A change of the phlo, of
the carrier, of the starved mark, or the removal of the record each
changes the block hash, and both validation functions refuse the block
that keeps the old hash. The record and its carrier pass through the block
message and back to the events of the space unchanged.

Replay also refuses such a log on its own. In
`guard_record_carrier_spec`, the log with the record moved to the send,
with a phlo of 13 or 15, or with the record removed is refused by the
guard walk under each arrival order.

### Where the cost of play differs

For the program with a datum that fails, the two forced orders differ in
the cost-log entries named `search` and in no other entry:

| Program | Sends first | Receive first |
| --- | --- | --- |
| guard, two data | 929; search 1 entry, 54 | 953; search 3 entries, 78 |
| no guard, two data | 855; search 1 entry, 19 | 846; search 2 entries, 10 |
| guard, one datum | 719; search 1 entry, 24 | 719; search 2 entries, 24 |

The cost log has no entry for the guard charge alone. The cost of play
differs by arrival order with no guard too.

### More shapes

Each program was replayed as before: both forced logs under both orders
and 200 times at eight threads, and each distinct log of 200 plays at
eight threads three times under each scheduler. Every replay accepted its
log and gave the root, cost, COMMs and fired bodies of its own play.

| Program | Distinct logs in 200 plays | Costs of play seen |
| --- | --- | --- |
| join of two channels, one datum each | 6 | 1087, 1097 |
| join, one channel with a datum that fails | 25 | 1266 to 1359 |
| persistent receive, three data, one fails | 117 | 1463 to 1557 |
| two guarded receives, one datum | 12 | 1179 to 1213 |
