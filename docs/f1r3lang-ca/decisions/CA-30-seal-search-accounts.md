# CA-30: a search is charged to a seal on play and to the deploy on replay

Session Q, 2026-12-21. Branch `f1r3lang-ca/F-replay-persistent-typed`.

This record gives the cause of the play and replay cost gap that Session R
found. It fixes nothing. No source file changes with it.

This log cites no Glossary anchors. The STE Check and the reference checker
were not run.

## Summary

- Play and replay take the same charges. No charge is taken two times and no
  charge is missed.
- Play and replay put the search charge in different accounts. Play puts it
  on the seal that searches. Replay puts it on the deploy counter.
- The ledger drops a seal whose net work in a deploy is zero or less. A
  storage refund can make that net negative on one side only.
- The sum "deploy counter plus booked work" is then different on play and
  replay. The post-state root is the same.
- It is inherited. `ca-canary` at `59257ee1a` gives the same figures.
- It is not about typed channels and it is not about persistent receives.

## Where it was found

Session R's test `replay_persistent_typed_spec.rs` at `630e7731b`: a
persistent receive on a typed channel that holds two data. At that commit
the last step gives 448 phlo on play and 674 on replay.

## The mechanism

1. **Play charges a search where it happens.** The space calls the search
   charger from inside `produce` or `consume`
   (`storage/charging_rspace.rs`). The charge is made under the current seal
   record. When the funding meter gates that record, `CostManager::charge`
   sends the charge to the COMM ledger entry of the seal and not to the
   deploy counter (`accounting/mod.rs`).
2. **Replay does not search.** It follows the recorded COMMs. After the
   evaluation, `replay_charged` (and `replay_runtime.rs` in the node) asks
   the space for the work of each recorded search and adds the cost to the
   result with `EvaluateResult::charge_search`. That amount goes to the
   deploy counter. No seal gets it.
3. **A COMM that removes a datum refunds its storage.** The refund goes to
   the seal that paid for the storage. For a large datum the refund is
   larger than the other charges of that seal in the deploy.
4. **The ledger keeps positive nets only.** `CommLedger::take_work` returns
   the seals whose net work is above zero and drops the others
   (`accounting/comm_ledger.rs`).

On play the search is inside the net of the seal. On replay it is not. So
the net of that seal is smaller on replay by the cost of its searches. When
the smaller net is below zero, it is dropped, and the part below zero is
lost from the sum on replay only.

### The figures of R's failing step

Scratch prints, since removed, gave the net work of each seal before
`take_work` drops the negative ones.

| | Play | Replay |
| --- | --- | --- |
| Deploy counter | 16 | 572 |
| Seal of deploy 2 (the receive) | +322 | −226, dropped |
| Seal of deploy 5 (the trigger) | 94 | 86 |
| No seal | 16 | 16 |
| Sum | 448 | 674 |

The searches cost 8, 315 and 233. Replay's counter is 16 + 556. The seal of
deploy 2 differs by 548, which is 315 + 233. The seal of deploy 5 differs by
8. Replay's −226 is dropped, so replay's sum is 226 more.

The two lists of charges were compared with the search entries taken out of
play's list and both lists sorted. They are equal entry for entry. The work
that replay's `search_work` returns gives the same three costs that play
charged.

### What it is not

- **Not the search charged again for each candidate.** The search of the
  receive is priced one time, with two candidates and 925 bytes.
- **Not a guard.** No guard is charged in these programs.
- **Not a different refund.** The refunds are the same on both sides.
- **Not typed channels.** A typed datum is large, so its refund is large.
  An untyped string of 400 characters does the same.
- **Not persistent receives.** R's linear test fails in some runs and passes
  in others. It depends on which of the two data the receive takes. Six
  runs gave 126 against 441 four times and 544 against 544 two times.

Play also loses a refund. In the linear case the seal of deploy 2 has a net
of −19 on play, and that is dropped too. The loss is on both sides, but it
is not the same amount.

## The smallest reproduction

`rholang/tests/ca_30_seal_search_accounts_spec.rs`. It needs no feature and
no theory. Three deploys:

1. `for (_ <- @"send-one") { @"u"!("xxx…") } | for (_ <- @"receive") { for (@d <- @"u") { @"received"!(1) } }`
2. `@"send-one"!(Nil)`
3. `@"receive"!(Nil)`

The meter gates every seal, as in R's harness. The figures are for the third
deploy.

| Length of the string | Play | Replay | Test |
| --- | --- | --- | --- |
| 200 | 355 | 355 | passes |
| 400 | 228 | 270 | fails |
| 2000 | 126 | 803 | fails |

- At 200 the net of the seal is positive on both sides (229 and 152).
- At 400 it is positive on play (102) and negative on replay.
- At 2000 it is negative on both sides.

For each length the test also asserts, and these pass:

- the post-state roots are equal;
- replay uses every recorded event;
- the charges that are not a search are the same on both sides;
- replay charges no search as it goes;
- replay's counter is more than play's by the search that play charged.

The two tests that fail do so only at the last assertion, the sum.

## ca-canary

`ca-canary` at `59257ee1a` has it. The same three programs give 355 and 355,
228 and 270, 126 and 803.

Two limits of that run:

- Canary pins `nightly-2026-02-09`. This workspace cannot download it. The
  run used stable 1.97.0 with `RUSTC_BOOTSTRAP=1`.
- Canary has no guard replay step and no guard charge fields. The scratch
  copy of the test left those out. That copy is not committed.

## Where the node stands

Read:

- **User deploys in the v6 executor.** `EnvelopeExecutor::run` and
  `replay_one` set a meter that gates, and both hold `free_searches` for the
  whole run. With free searches play charges no search and replay adds none.
  The condition cannot occur.
- **The classic path.** No meter is set, so no charge is gated. The search
  goes to the deploy counter on both sides.
- **System deploys.** `SystemGate` sets a meter that gates every seal. Only
  the close block deploy gets free searches.
- **The only other system deploy is the slash.** `SystemDeployEnum` has
  `Slash` and `Close`. The v6 block executor voids a block that has slash
  records before it runs anything, and it calls `compute_state_gated` with
  the close block deploy only.

Run, on this branch:

- **A slash under a gate that gates every seal, played and replayed.** Test
  `a_slash_under_a_gate_that_gates_every_seal_replays_to_the_root_it_played`
  in `casper/tests/v6/pos_bond_admin_spec.rs`. It calls
  `compute_state_gated` and `replay_compute_state_gated` directly, because
  the block executor does not run a slash. It passes: the gated play gives
  the root of the play with no gate, and the replay, with the gate and with
  no gate, gives that root.
- **The ledger in that run.** A scratch print in `eval_system_deploy`, since
  removed, showed the work of the slash:

  | | Work with no seal | Work under a seal | COMMs |
  | --- | --- | --- | --- |
  | Play, gated or not | 64,076 | none | 59 |
  | Replay | 59,298 | none | 59 |

  Play books the searches and replay does not: the difference is 4,778. But
  all of it is under no seal. `charge_recorded_work` returns at once when no
  entry has a seal, so no wallet is charged and the root is the same.
- **The node's own slash tests** pass on this branch:
  `a_block_with_slash_records_is_void_for_reason_b`,
  `a_slash_moves_the_offenders_bond_to_the_compute_wallet`, and the two
  tests of `slash_recovery_spec`.

So, for the question "does play book a search to a seal that replay does
not, in a system deploy other than the close block": in the run, play books
searches that replay does not, to no seal, and no value that consensus sees
is different.

### What this does not show

- **No continuation under a seal fired in the slash.** The contracts that a
  slash runs are from genesis and carry no seal. The run does not show what
  happens if a continuation that a user installed fires inside a slash. No
  way to make one fire there was found, and none was ruled out.
- **The work with no seal is different on play and replay.** Nothing reads
  it for a slash today. `record_close_phlo` reads it for the close block
  only, and the close block has free searches. A later change that reads it
  for another system deploy would see the difference.
- **`compute_state_gated` takes user deploys too.** The node passes none. A
  caller that passes user deploys with a gating meter and no free searches
  is the condition of this record.

## What a fix would have to choose

Not decided here. The choices seen:

- Replay books each search to the seal that play charged, and not to the
  counter.
- Play charges a search to the deploy counter and not to the seal.
- `take_work` carries a negative net and does not drop it. This alone
  makes the sums equal, but the per-seal work stays different.
- Searches are free wherever a meter gates, as the v6 executor already does
  for user deploys.

## Checks

On `630e7731b`, not changed, feature `f1r3lang-ddl` on, debug build:

| Tests | Result |
| --- | --- |
| `seal_record_spec` | 20 passed |
| `guard_seal_spec` | 17 passed |
| `guard_replay_spec` | 16 passed |
| `replay_persistent_typed_spec` | 1 fails each run; the linear test fails in some runs |

With this record:

| Tests | Result |
| --- | --- |
| `ca_30_seal_search_accounts_spec`, no feature | 1 passed, 2 failed, as the table above says |
| `casper --test mod`, the five slash tests named above | 5 passed |

Not run: the other `rholang` tests, the other `casper` tests, the node.
