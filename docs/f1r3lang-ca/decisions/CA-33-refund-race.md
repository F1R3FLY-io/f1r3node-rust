# CA-33: the storage refund of a system process's answer depends on which side arrives second

Session Q, 2026-12-22. Written on branch `f1r3lang-ca/G-5-guard-comparison`.

This record gives the cause of the intermittent 88-phlo difference between
play and replay in `f1r3lang_where_e2e`, and what was run on the node's v6
path. It fixes nothing. No source file changes with it.

This log cites no Glossary anchors. The STE Check and the reference checker
were not run.

## Summary

- A system process sends its answer with no seal (`contract_call.rs`,
  `seal: None`). The storage of the answer is charged to the seal that is
  current. The stored datum does not record that seal.
- At the COMM that removes the answer, the refund goes to the current seal
  when the answer arrives second, and to the stored datum's seal when the
  receive arrives second. The stored datum has no seal.
- So the account that gets the refund depends on which of the two arrives
  second. Play and replay each run that race. Replay fires the recorded COMM
  when the second side arrives, whichever side that is.
- **On the v6 executor the order changes a wallet.** With the order forced,
  the party whose continuation calls the system process pays 53 phlo more
  when the receive arrives second. The settlement debit and the wallet
  balance differ by 53. The firing deploy's recorded cost is the same.
- **Play and replay were never seen to differ on the v6 executor.** In every
  run both took the same order. The race window was not hit there.
- The same `seal: None` line is on `ca-canary` at `59257ee1a` and on
  integration at `1bd3114c9`.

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

## The mechanism, from the captured failure

Scratch prints, since removed, gave the account of each charge on both
sides of one failing deploy.

- The two lists of charges are the same but for one entry:
  "produces storage refund: −88".
- On play it had no seal record. On replay it was under the deploy's seal.
- In play's event log the answer on `ack` is before the receive. So the
  receive arrived second on play, and the answer arrived second on replay.
- The searches were the same on both sides.

88 is the storage of the answer of the install process. The right total is
the higher one; the side where the receive arrived second is 88 lower,
because an unsealed refund lowers the deploy counter.

The rule is in `storage/charging_rspace.rs`: the payer of a datum's refund
is `seal::current()` when the datum triggered the COMM, and the stored
record of the datum when it did not.

This is not test interference. No state is shared between tests. Each test
has its own runtime with two worker threads, and the race is inside one
deploy. `--test-threads=1` makes it rare and does not remove it.

## What was run on the v6 executor

`casper/tests/v6/ca_33_refund_race_spec.rs`, one test, which passes. It
pins today's behaviour.

One party, the installer, installs a continuation. Another party fires it.
So the body runs under the installer's seal, which the firing envelope's
funding gates. The body calls `rho:io:stdoutAck` and receives the answer.
The order is forced by a chain of local COMMs:

- **Receive second:**
  `so!("CA-33", *ack) | chain | for (_ <- tN) { for (@_ <- ack) { Nil } }`
- **Answer second:**
  `for (@_ <- ack) { Nil } | chain | for (_ <- tN) { so!("CA-33", *ack) }`

The two programs have the same parts. Which arrived second is read from the
recorded event log and asserted.

| Chain | Receive second | Answer second | Difference |
| --- | --- | --- | --- |
| 1 step: installer's work | 730 | 677 | 53 |
| 1 step: installer's debit and wallet | 735 | 682 | 53 |
| 3 steps: installer's work | 1,164 | 1,111 | 53 |
| 3 steps: installer's debit and wallet | 1,171 | 1,118 | 53 |

For each program, play and replay agree: the post-state root, the
settlement, the work of the seals and the recorded cost. The firing
deploy's recorded cost, its own work and the work under no seal are the same
for both orders.

So on the v6 path the values that the order changes are consensus-visible:
the settlement's debit of the installer and the installer's wallet.

### What this does and does not show

- It shows that the order changes a wallet.
- It does not show play and replay taking different orders. The two
  programs are not one program; each fixes its order.
- The 53 is the same for 1 step and for 3. It was not traced to one charge
  on the v6 path. The two programs put the call and the receive in
  different places, so a part of the 53 can be that and not the refund.

### The race itself on the v6 executor

- The plain racing body, `so!("CA-33", *ack) | for (@_ <- ack) { Nil }`,
  took "answer second" in 14 of 14 runs, on play.
- With one local COMM before the receive it took "receive second" in 10 of
  10 runs.
- No program was found where both orders occur in an unloaded run. A run
  under load (six busy threads, 40 rounds) did not finish in the time
  allowed and gave no result.
- Replay's own order cannot be read from the replayed block. If it differs
  from play's, the settlement would differ by the refund, and the replayed
  settlement is compared with the recorded one.

## Through `compute_state_gated`

The same two bodies, as one deploy, under a `SystemGate` whose meter gates
every seal. It could not be run to the end.

- **On the v6 genesis** a user deploy through `compute_state_gated` stops
  with `SystemRuntimeError(ConsumeFailed)`.
- **On a genesis without the v6 version** the play with no gate runs: cost
  2,628 for "receive second" and 2,627 for "answer second". With the gate,
  `charge_recorded_work` stops with "insufficient funds: balance 0,
  requested 2247". The amount it asks of the wallet is 2,247 for both
  orders.

So on this path the amount that `charge_recorded_work` asks of the seal's
wallet did not differ by order. The post-state root and the recorded cost
under the gate were not reached. The node calls `compute_state_gated` with
no user deploys.

These runs are not in the committed test.

## The smallest reproduction

- **Of the order changing a wallet:** the committed test.
- **Of play and replay differing:** none that is deterministic. The racing
  deploy is
  `new so(`rho:io:stdoutAck`), ack in { so!("x", *ack) | for (@_ <- ack) { Nil } }`
  under a meter that gates the seal, repeated under load.
  `f1r3lang_where_e2e` on `d7dcabe1b` shows it in about 1 run in 15 with
  `--test-threads 32`.
- A test-only system process that holds its answer on one runtime and not
  on the other would make it deterministic in the `rholang` harness. The
  node's runtime manager takes no extra system process, so that cannot be
  done on the v6 path. It was not built.

## What a fix would have to choose

Not decided here. The choices seen:

- A system process's answer carries the seal that paid for its storage.
- The refund of a datum with no seal goes to the seal that is current,
  whichever side arrives second.
- The storage of an answer with no seal is not charged to a seal.

## Checks

| Tests | Result |
| --- | --- |
| `casper --test mod ca_33`, feature on | 1 passed |

Not run for this record: the other `casper` tests, the node.
