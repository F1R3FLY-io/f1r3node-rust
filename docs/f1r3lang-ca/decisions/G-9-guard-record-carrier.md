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
