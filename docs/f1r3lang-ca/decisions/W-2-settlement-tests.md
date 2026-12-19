# Settlement-level tests for guard charging

Branch `f1r3lang-ca/W-2-settlement-tests`, cut from `f1r3lang-ca/W-2` at
`1748e1d`. Written by Session B from the section "For Sessions B and D" of
[W-2](W-2.md). Tests only. Not merged. No test is marked ignored.

The subject is [cost accounting](../Glossary.md#cost-accounting). The STE
Check and the reference checker were not run.

File: `casper/tests/v6/guard_charge_settlement_spec.rs`. Each test runs
signed deploys through `EnvelopeExecutor::execute` and `replay`, reads the
guard-charge records from the arrivals in each processed deploy's log, and
reads wallet balances at the settled root.

The deployer is `alice`. The seal `t1` of the guard is a cosigner, `carol`,
named by `rho:system:cosignerId:0`, so that guard charges are the only
charges on her wallet. The guard is `{% r == 1 %}[c]`.

## Results at `1748e1d` (run, not read)

| Test | Result | Why |
| --- | --- | --- |
| funded guard draws cost times price | fails | no arrival carries a record: the list is empty |
| underfunded receive drained and starved | fails | no record, so no starved record |
| early starvation replays with the smaller charge | fails | no record in the played block to shorten |
| a charge above the recomputed cost is invalid | fails | no record in the played block to raise |
| a charge for work not in the run is invalid | fails | replay accepts a record that this test adds to a run with no guard |
| price zero | passes | nothing is charged for a guard today at any price |

The first four fail at the first assertion that needs step 2c of W-2 (play
fills the record). The fifth fails because replay does not read the record
(step 3). The sixth passes now and must still pass after the wiring.

## Choices that may need tuning when the wiring lands

1. **Underfunded.** `carol` holds 50 and the price is 1. The gate admits the
   deploy: a cosigner named only by a guard's seal is not committed by the
   gate at `1748e1d`. The receive meets 120 data that its guard refuses. The
   test requires a starved record, a charge of at most 50, and a balance of
   50 less the charge. It does not require the balance to be exactly zero.
2. **A later arrival.** A second block sends `1`, which the guard accepts.
   The test requires no record, no charge, and no COMM.
3. **Early starvation.** The test cuts the recorded log after the first
   arrival that carries a record, halves that record's phlo and sets its
   starved flag. It leaves the recorded cost of the deploy as played. If
   replay compares that cost, the test must also lower it.
4. **The deploy's limit is 100,000.** At 1,000 the deployer's own five sends
   run out of phlo.

## The early-starvation fixture, corrected (2026-12-19)

Session C ran the six tests on a trial merge of W-2 (`7a9b228`), this branch
and G-1. Five passed. The early-starvation test failed on its own fixture, for
three reasons that Session C found:

- it cut `deploy_log` and left `user_log` at its old range;
- it kept the recorded cost of the run that made the COMM;
- it halved the phlo, and a stop is valid only at an operation boundary.

The fixture no longer forges a record by hand. It signs one deploy and plays
it twice: once where the seal's wallet covers the guard, and once on a second
shard where that wallet holds one unit less than the guard's cost times the
price. The second play is a true starved run, so its record has a consistent
log, range and cost and stops at an operation boundary. The test replays that
record on the funded state. This is choice 3 above, replaced.

The assertions are the same: the replay is valid, the seal's wallet pays the
declared phlo times the price, `fired` holds no datum, and the root differs
from the root of the true play. Two are added: the true play is not starved
and does fire, and the record does declare starvation with less than the true
cost.

Run on the trial merge of W-2 `7a9b228`, this branch and G-1 `1c8cd43`, with
the feature on: 6 passed. In that run the guard's true cost is 23, the wallet
of the short play holds 68 at price 3, and the record stops at 11.

Session C's two shape changes need no change here: an arrival with no work at
a starved receive has no entry (the later-arrival test already requires no
record there), and the surface of a `[t1]` debit has owner t1 with the
envelope and price of the receive's record (the tests read debits by t1's
wallet).
