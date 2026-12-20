# OPT-P: the optimization ledger

One row per finding from any session. Risk classes:

- **R0 observation** — a measurement or a fact, no code change.
- **R1 local** — a change with no effect on stored bytes or execution
  (a cache, a lock scope, an allocation removed); proven by the golden
  root and `seal_record_spec`.
- **R2 stored-bytes** — a change to stored bytes; needs a protocol-version
  gate and a ruling.
- **R3 execution** — a change that could alter execution or a charge; out
  of bounds without a ruling, and never in the consensus protocol.

Session C owns this ledger; other sessions send findings and C merges them.

| ID | Session | Area | Finding | Risk | State |
| --- | --- | --- | --- | --- | --- |
| P-001 | C | accounting | `ca/fix-cost-charge-hot-path` (cb49f4fc): narrowed cost lock, base58 `OnceLock` cache, `as_base58` call sites. All three already in the candidate (evolved: separate credits lock, `on_work_of`). Not merged. | R1 | closed, already present |
| P-003 | C | where / generated logic | Baseline counts (W1-W7, `opt_workloads.rs`): all workloads scale linearly except W6 (generated-logic where), whose seal phlo grows super-linearly (687 -> 10,992 -> 175,872 at size 1/4/16). W6 is the heaviest per-arrival path in the set and the first target for allocation/hashing counters. | R0 | open, measured |
| P-002 | C | casper replay | `replay_runtime.rs:552` compares deploy cost alone (`processed_deploy.cost.cost != user_eval_result.cost.value`), not seal-record-aware. Under seal records gated guard/search work is booked on the payer ledger, off `cost`; the invariant is `cost + ledger`. Holds today only because gated work lands on the ledger on both play and replay. If replay's `charge_search` (line 523) adds to `cost` what play booked to the ledger, the check false-positives a `ReplayCostMismatch`. Interpreter-level divergence already visible (install deploy: cost 7524 play / 8805 replay, ledgers 36,896 / 35,615, sums equal; `f1r3lang_where_e2e.rs`, "phlo in all on replay"). | R0 | open, for ruling |

## Counters

The counter API is `shared::rust::perf_counters` behind the `perf-counters`
cargo feature of `shared` (commit 5f5a4804), off by default, no call sites.
Sessions add call sites only in their own layer: Q in rspace++ and the
reducer; R in the f1r3lang data path; S in install, the checker, the gate
and settlement. A tenth counter is added only by asking Session C; nobody
else edits `perf_counters.rs`.
