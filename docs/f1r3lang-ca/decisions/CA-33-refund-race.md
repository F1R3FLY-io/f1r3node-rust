# CA-33: the storage refund of a system process's answer depends on which side arrives second

Session Q, 2026-12-22. Branch `f1r3lang-ca/F-ca-33-refund-race`, cut from
integration at `1bd3114c9`.

This record gives the cause of the intermittent 88-phlo difference between
play and replay in `f1r3lang_where_e2e`, and what was run on the node's v6
path. It fixes nothing. No source file changes with it.

This log cites no Glossary anchors. The STE Check and the reference checker
were not run.

## A second correction, 2026-12-22

The version of this record at `8e580257` called the harness reproduction
deterministic. **It was not.** Its two programs held one side with a chain
of local COMMs, and that does not hold the order in the harness. When the
tests were made to read the order from the event log, they failed in 12 of
40 runs. They are replaced. The order is now held by two system processes
that the test adds, each of which waits before it answers. The section
"The reproduction in the harness" below is the new one.

## A correction first

The first version of this record, on `G-5-guard-comparison` at `7b9f1312`,
said that on the v6 executor the order changes the installer's wallet by 53
phlo. **That was wrong.** The two programs it compared did not have the same
shape. The 53 is 42 phlo of substitution and 11 of one variable evaluation,
both from where the call and the receive were placed. With two programs of
one shape, the installer pays the same in both orders on the v6 executor.
See "On the v6 executor" below.

## Summary

- **In the `rholang` harness the account of the refund depends on the
  order.** When the receive arrives second, the refund of the answer's
  storage goes to no seal and lowers the deploy counter. When the answer
  arrives second, it goes to the seal that is current. With play held to one
  order and replay to the other, "phlo in all" differs by the refund, every
  run. These are asserting tests.
- **Replay does take another arrival order than play.** Seen directly: in a
  racing deploy with the rule on, the side that triggered the COMM on `ack`
  differed between play and replay in 3 of 60 rounds.
- **On the v6 executor no value that consensus sees was found to depend on
  the order.** The installer's seal work, its settlement debit, its wallet,
  the firing deploy's recorded cost and the work of no seal are the same in
  both orders. This is a test too.
- **Why the two differ is found.** The v6 executor turns on the storage
  rule "left in space". With that rule the space remembers, for each datum,
  the seal that was current when it was sent, and refunds to that seal. The
  stored `seal` field of the datum is not used. The harness does not turn
  the rule on. See "Where the seal is attached on the v6 path".
- **Play and replay were not seen to take different orders on the v6
  executor.**
- The `seal: None` line is the same on `ca-canary` at `59257ee1a`.

## Where it was found

`f1r3lang_where_e2e` fails now and then on "phlo in all on replay, deploy
1", by 88, on a different test each time. Deploy 1 is the theory install:

```
install!(name, bytes, *ack) | for (@_ <- ack) { Nil }
```

On `ground-integration-2` at `d7dcabe1b` it failed in about 1 run in 15
with many threads. On integration at `1bd3114c9` it did not fail in 28 runs.
That is not proof of absence: at the rate seen, 28 clean runs come by chance
about one time in eight.

## The mechanism, in the harness

- A system process sends its answer with no seal (`contract_call.rs`,
  `seal: None`). The storage of the answer is charged to the seal that is
  current. The stored datum does not record that seal.
- The refund rule is in `storage/charging_rspace.rs`. The payer of a
  datum's refund is `seal::current()` when the datum triggered the COMM, and
  the stored record of the datum when it did not.
- So when the receive arrives second, the payer is the stored record, which
  is none.
- Play and replay each run the race. Replay fires the recorded COMM when
  the second side arrives, whichever side that is.

In the captured failure the two lists of charges are the same but for one
entry, "produces storage refund: −88". On play it had no seal record. On
replay it was under the deploy's seal. In play's event log the answer is
before the receive. The searches were the same. 88 is the storage of the
answer of the install process.

This is not test interference. No state is shared between tests. Each test
has its own runtime with two worker threads, and the race is inside one
deploy. `--test-threads=1` makes it rare and does not remove it.

## The reproduction in the harness

`rholang/tests/ca_33_refund_account_spec.rs`, no feature needed.

The test adds two system processes to each runtime, `test:ca-33:answer` and
`test:ca-33:release`. Each sends `Nil` on its argument after a wait. One
program is used for every case:

```
new answer(`test:ca-33:answer`), release(`test:ca-33:release`), ack, go in {
  answer!(*ack) | release!(*go) | for (_ <- go) { for (@_ <- ack) { Nil } }
}
```

- **Receive second:** `answer` does not wait, `release` waits 400 ms.
- **Answer second:** `answer` waits 400 ms, `release` does not wait.

The play runtime and the replay runtime each get their own pair, so the two
can be held to different orders. The order on play is read from the event
log and asserted. The meter gates every seal. The storage of the answer
is 38.

Both processes wait: the one that is to arrive first waits 100 ms and the
other 500 ms.

### Three asserting tests: the rule off

| Play | Replay | Play, phlo in all | Replay, phlo in all |
| --- | --- | --- | --- |
| Receive second | Receive second | 2,906 | 2,906 |
| Answer second | Answer second | 2,944 | 2,944 |
| Answer second | Receive second | 2,944 | 2,906 |
| Receive second | Answer second | 2,906 | 2,944 |

- `the_refund_of_an_answer_goes_to_no_seal_when_the_receive_arrives_second`:
  the first two rows. The deploy counter and the work of no seal are 38
  lower, and the work of the seals 38 higher, when the receive arrives
  second.
- `play_with_the_answer_second_and_replay_with_the_receive_second_differ_by_the_refund`:
  the third row.
- `play_with_the_receive_second_and_replay_with_the_answer_second_differ_by_the_refund`:
  the fourth row.

The last two are the 88 of `f1r3lang_where_e2e`, made on purpose: one
program, play and replay held to different orders, and the two totals differ
by the refund. In all four rows the post-state roots are equal and replay
uses every recorded event.

### One asserting test: the rule on

`under_the_left_in_space_rule_of_the_v6_executor_the_order_changes_nothing`.
The same four rows give the same deploy counter and the same work for each
seal on play, the same on replay, and the same "phlo in all" on play and
replay.

The file passed in 30 runs of 30, and in 5 runs of 5 with eight test
threads.

### The six odd rounds of the first tally

A first tally, with the process that is to arrive first not waiting at all,
gave figures of the other order in 6 of 48 rounds. In two of them play had
the event log of "answer second" and the counter of "receive second".

- The counter is not read at another moment, and there is no second COMM on
  `ack`.
- **The program has two answers of a system process**, each with a storage
  of 38: the one on `ack` and the one on `go`. A scratch print of the payer
  of each refund showed which one moved.
- With no wait, the answer on `go` races the receive on `go`. In the odd
  rounds the answer on `go` was stored before its receive arrived, so its
  refund went to no seal. The order on `ack` was the one held.
- So the odd rounds were CA-33 on the test's own second pair. With a wait
  of 100 ms on the first process, the tally gave 12 rounds of 12 for each
  of the four rows.

## On the v6 executor

`casper/tests/v6/ca_33_refund_race_spec.rs`, 2 tests, which pass. The
first is described here and the second under "Why play and replay split
the two refunds differently". It passes unchanged on integration at `1bd3114c9`.

One party, the installer, installs a continuation whose body is one of the
two programs above. Another party fires it. So the body runs under the
installer's seal, which the firing envelope's funding gates. Which side
arrived second is read from the recorded event log and asserted.

| Chain | Installer's work, both orders | Installer's debit and wallet, both orders |
| --- | --- | --- |
| 3 | 1,611 | 1,620 |
| 6 | 2,262 | 2,274 |

The same holds with the theory install process in place of
`rho:io:stdoutAck`: 3,050 and 3,060 for a chain of 3, 3,701 and 3,714 for a
chain of 6. That run needs the feature and is not in the committed test.

In both orders the firing deploy's recorded cost is 40, its own work is 23
and the work of no seal is 17. For each program, play and replay agree on
the post-state root, the settlement, the work of the seals and the recorded
cost.

### The 53 of the first version, traced

A scratch print of every charge, since removed, was taken for the two
programs of the first version, and the two lists were compared.

| Charge to the installer's seal | Receive second | Answer second |
| --- | --- | --- |
| Storage and refund of the held continuation | +211 −275 | +169 −233 |
| Refund of the receive on `ack` | −101 | −165 |
| Refund of the answer | −102 | −38 |
| Substitution of the held body | 160 | 118 |
| Variable evaluation | 11 | none |
| Sum of these | −96 | −149 |

- The held continuation nets −64 in both.
- The two refunds of the COMM on `ack` sum to −203 in both. The side that
  was stored gets 64 more refund, the storage of its event.
- **On the v6 executor the refund of the stored answer went to the
  installer's seal.** It did not go to no seal.
- What is left is substitution, 160 against 118, and one variable
  evaluation of 11. 42 + 11 = 53. Both come from which body was under the
  chain. The first version's programs were not of one shape.

### Where the seal is attached on the v6 path

It is not attached to the datum. The executor gives the cost manager a
second way to refund.

- `EnvelopeExecutor` calls `cost.charge_storage_left_in_space()` for play
  (`casper/src/rust/v6/executor.rs`, line 267) and for replay (line 340).
- With that set, `ChargingRSpace::produce` and `consume` take another
  branch (`storage/charging_rspace.rs`, `if
  self.cost.storage_left_in_space().is_some()`). At each send it tells the
  rule the datum's id and `seal::current()`
  (`accounting/storage_rule.rs`, `LeftInSpace`).
- At a COMM, `left_in_space_match` refunds a removed datum to
  `rule.removed_datum(id)`: the seal that was current at the send. The same
  for a removed continuation. It does not read the datum's stored `seal`
  for the refund.
- So the answer of a system process, sent with `seal: None`, still has a
  payer: the seal under which the system process sent it.
- Without the rule, `handle_comm` runs. It reads the stored `seal`, which
  is none for such an answer. That is the harness, and any runtime that does
  not set the rule.

The rule keeps its table for one run. A datum left in the space by an
earlier run is not in the table, and `removed_datum` gives no payer: there
is then no refund, in either order.

**Run:** the asserting test of `ca_33_refund_account_spec.rs` sets the rule
in the harness. Every order then gives the same deploy counter and the same
work for each seal and for no seal.

**The table lasts one run, and that is deliberate.** A datum that an
earlier run left in the space is not in the rule's table. When a later run
removes it, `removed_datum` gives no payer and nobody gets a refund. The
test `a_run_gets_no_refund_for_what_an_earlier_run_left` in
`rholang/tests/storage_left_in_space_spec.rs` pins exactly this: the later
run's storage is 0, and no "comm event storage cost" is charged. No comment
in `storage_rule.rs` says it. So for the team: the storage of a datum that
outlives its run is paid for good, by the seal that sent it.

**So CA-33 is a property of a run that does not set the left-in-space
rule.** In this repository that is the `rholang` harness and the classic
path. On the classic path no meter is set, so no seal is gated and both
accounts are the deploy counter.

### Why play and replay split the two refunds differently

In the harness with the rule on, one run gave −101 and −102 on play and
−165 and −38 on replay, for the COMM on `ack`.

- **Both sides remove the same datum and the same continuation.** The
  datum is the answer. Its id is the id of the call that the system process
  answered. It has no stored seal, and the rule has its payer: the seal
  under which the call was made.
- **The two sides took different arrival orders.** `left_in_space_match`
  gets the side that triggered the COMM.
  - Triggered by the receive: the receive's storage, 101, goes back to the
    current seal. The stored answer gets its storage and the storage of its
    event, 38 + 64 = 102, back to its recorded payer.
  - Triggered by the answer: the stored receive gets 101 + 64 = 165 back to
    its recorded payer. The answer gets 38 back to the current seal.
- **The 64 is not lost and does not move between seals.** The side that was
  stored paid 64 for its event when it was stored, and gets it back when it
  is removed. The net for each seal is the same in both orders.

Run: a racing deploy with two seals (one deploy installs the receive,
another calls the system process), the rule on and searches free, 60
rounds. The trigger on `ack` differed between play and replay in 3 rounds.
The work of each seal was the same on play and replay in all 60.

On the v6 executor the same case is a committed test:
`a_receive_of_one_party_and_an_answer_called_by_another_replay_to_the_same_accounts`.
One party installs the receive. Another party's deploy calls the system
process, in two shapes. Play and replay give the same work for each seal,
the same settlement, the same root and the same recorded cost.

### The race itself on the v6 executor

- The plain racing body, `so!("CA-33", *ack) | for (@_ <- ack) { Nil }`,
  took "answer second" in 14 of 14 runs, on play.
- A run under load (six busy threads, 40 rounds) did not finish in the time
  allowed and gave no result.
- Replay's own order cannot be read from the replayed block.

## Through `compute_state_gated`

The first version's two bodies, as one deploy, under a `SystemGate` whose
meter gates every seal. It could not be run to the end.

- **On the v6 genesis** a user deploy through `compute_state_gated` stops
  with `SystemRuntimeError(ConsumeFailed)`.
- **On a genesis without the v6 version** the play with no gate runs. With
  the gate, `charge_recorded_work` stops with "insufficient funds: balance
  0, requested 2247". The amount is 2,247 for both orders.

The post-state root and the recorded cost under the gate were not reached.
The node calls `compute_state_gated` with no user deploys. These runs are
not in a committed test.

**Not run with the programs of one shape. It cannot be made to run to the
end from a test.** On the v6 genesis the user deploy
stops before the term runs. On the other genesis the seal's wallet does not
exist, and `charge_recorded_work` charges that wallet. A genesis that has
both would be needed.

## What a deterministic replay refusal would need

No test here makes play and replay take different orders. For that, the
runtime manager would have to let a test add a system process to the
runtimes it makes for play and for replay, as `create_rho_runtime` already
does with `extra_system_processes`. The test's process would hold its
answer on one of the two runtimes until the receive is stored, and send at
once on the other. With that, one program gives "answer second" on play and
"receive second" on replay, and the v6 replay's own comparison of the
settlement and the recorded cost says whether it refuses.

## Also on this branch

`rholang/tests/ca_30_seal_search_accounts_spec.rs`, the three-row untyped
reproduction of CA-30, as on `F-replay-persistent-typed` at `3d25af3f`. It
is a CA-30 test, not a CA-33 one. One of its three tests passes and two fail
by design. It is here because the manager asked for it on this branch.

## What a fix would have to choose

Not decided here. The choices seen:

- A system process's answer carries the seal that paid for its storage.
- The refund of a datum with no seal goes to the seal that is current,
  whichever side arrives second.
- The storage of an answer with no seal is not charged to a seal.

## Checks

On this branch, debug build.

| Tests | Result |
| --- | --- |
| `casper --test mod ca_33`, feature on | 2 passed |
| `rholang --test ca_33_refund_account_spec` | 4 passed; 30 runs of 30 |
| `rholang --test ca_30_seal_search_accounts_spec` | 1 passed, 2 failed, by design |

Not run for this record: the other `casper` and `rholang` tests, the node.
