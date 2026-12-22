# CA-33: the storage refund of a system process's answer depends on which side arrives second

Session Q, 2026-12-22. Branch `f1r3lang-ca/F-ca-33-refund-race`, cut from
integration at `1bd3114c9`.

This record gives the cause of the intermittent 88-phlo difference between
play and replay in `f1r3lang_where_e2e`, and what was run on the node's v6
path. It fixes nothing. No source file changes with it.

This log cites no Glossary anchors. The STE Check and the reference checker
were not run.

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
  order.** This is now deterministic and is a test. When the receive arrives
  second, the refund of the answer's storage goes to no seal and lowers the
  deploy counter. When the answer arrives second, it goes to the seal that
  is current.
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

## The deterministic reproduction, in the harness

`rholang/tests/ca_33_refund_account_spec.rs`, 3 tests, no feature needed.
All pass. They pin today's behaviour. The third is described under "Where
the seal is attached on the v6 path".

Two programs of one shape. Each puts the call and the receive under one
continuation each. A chain of local COMMs holds one of the two:

```
new so(`rho:io:stdoutAck`), ack, u, t0, …, tN in {
  u!(Nil) | for (_ <- u) { FIRST } | chain | for (_ <- tN) { LAST }
}
```

- **Receive second:** FIRST is `so!("CA-33", *ack)`, LAST is
  `for (@_ <- ack) { Nil }`.
- **Answer second:** the two are exchanged.

The meter gates every seal, as in the harness where the failure was found.
The storage of the answer of `rho:io:stdoutAck` is 38.

| Chain of 3 | Receive second | Answer second | Difference |
| --- | --- | --- | --- |
| Deploy counter, play | 335 | 373 | −38 |
| Work of no seal | 1,220 | 1,258 | −38 |
| Work of the deploy's seal, play | 3,130 | 3,092 | +38 |
| Phlo in all | 4,685 | 4,723 | −38 |

The same three differences hold for a chain of 6, on replay, and when the
body is inside a continuation that another deploy fires (the second test).

For each program alone, play and replay agree: the same charges, the same
"phlo in all", the same root. The tests assert that. They do not make play
and replay take different orders.

The order is forced by the chain and was not read from the event log in
these tests.

## On the v6 executor

`casper/tests/v6/ca_33_refund_race_spec.rs`, 1 test, which passes with the
feature on and off. It passes unchanged on integration at `1bd3114c9`.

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

**Run:** the third test of `ca_33_refund_account_spec.rs` sets the rule in
the harness. The two orders then give the same deploy counter and the same
work for each seal and for no seal.

**So CA-33 is a property of a run that does not set the left-in-space
rule.** In this repository that is the `rholang` harness and the classic
path. On the classic path no meter is set, so no seal is gated and both
accounts are the deploy counter.

### Two things seen with the rule on, not followed further

- In the harness with the rule on, play and replay split the two refunds of
  the COMM on `ack` differently. Play: −101 to the receive, −102 to the
  answer. Replay: −165 and −38. The sums are the same, −203. The 64 is the
  storage of the stored side's event.
- If the receive and the answer had different payers, that split would move
  64 between two seals. **It was run on the v6 executor and did not
  happen:** one party installs the receive, another party's deploy calls the
  system process, four rounds in two shapes. Play and replay gave the same
  work for each seal, the same settlement and the same root. This run is not
  in a committed test.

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

**It was not repeated with the programs of one shape, because it cannot be
made to run to the end from a test.** On the v6 genesis the user deploy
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
| `casper --test mod ca_33`, feature on | 1 passed |
| `casper --test mod ca_33`, feature off | 1 passed |
| `rholang --test ca_33_refund_account_spec` | 3 passed |
| `rholang --test ca_30_seal_search_accounts_spec` | 1 passed, 2 failed, by design |

Not run for this record: the other `casper` and `rholang` tests, the node.
