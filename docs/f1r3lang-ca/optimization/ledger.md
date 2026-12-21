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
| P-003 | C | where / generated logic | Baseline counts (W1-W8, `opt_workloads.rs`): all workloads scale linearly except W6 (generated-logic where), whose seal phlo grows super-linearly (687 -> 6,870 -> 93,432 at size 1/4/16). W6 is the heaviest per-arrival path in the set and the first target for allocation/hashing counters. Figures retaken after the holds_comm funding fix (P-005); the first baseline measured no fired COMMs. | R0 | open, measured |
| P-005 | C (from Q) | harness / seal | No play COMM fired in the first baseline: the harness funded the deployer/seal wallet with exactly 1,000,000,000, one short of each COMM's hold (~1e9+130), so `seal::holds_comm` refused every COMM; replay followed the log, so `Pair::run` passed silently. Every COMM of W1,W2,W4,W5,W6,W7 was affected. Fixed by funding the wallet above the hold in `opt_workloads.rs`; added a `comms` column and a non-zero assertion per firing workload, and retook the baseline (P-003, counts-baseline.md). Harness-only; no change to node behaviour. | R0 | fixed |
| P-002 | C | casper replay | `replay_runtime.rs:552` compares deploy cost alone (`processed_deploy.cost.cost != user_eval_result.cost.value`), not seal-record-aware. Under seal records gated guard/search work is booked on the payer ledger, off `cost`; the invariant is `cost + ledger`. Holds today only because gated work lands on the ledger on both play and replay. If replay's `charge_search` (line 523) adds to `cost` what play booked to the ledger, the check false-positives a `ReplayCostMismatch`. Interpreter-level divergence already visible (install deploy: cost 7524 play / 8805 replay, ledgers 36,896 / 35,615, sums equal; `f1r3lang_where_e2e.rs`, "phlo in all on replay"). | R0 | open, for ruling |
| Q-01 | C (for Q) | guard pass / search | Q-01's asymmetry CONFIRMED at the function level: the pass (`is_candidate`) refuses two binds on one channel taking the same datum (distinct-index rule); the search (`dfs_over_matches`) admits it for a persistent datum (not tracked in `used`). Since pricing is only in the pass, such a COMM's guard decision is charged nothing. Unit tests pin both rules: `guard_pass.rs::tests::the_pass_refuses_two_binds_on_one_channel_taking_the_same_datum` and `space_matcher.rs::tests::dfs_admits_one_persistent_datum_for_two_binds_on_one_channel` (`is_candidate` is used by both the play pass and the replay guard-walk). REACHABILITY: Q-01's literal term `for (@x <- @"q" & @y <- @"q" …)` does NOT parse — the front end rejects a join whose two binds name the same channel ("Receiving on the same channels is currently not allowed"), so the predicted end-to-end COMM cannot be deployed as written (`guard_pass_charge_hole_spec.rs::q01_literal_same_channel_join_is_a_parser_error`). The hole IS expressible by aliasing — two distinct bind variables resolving to one channel: `for (u <- a & v <- b) { for (@x <- u & @y <- v …) }` — which parses (`…::q01_aliased_same_channel_join_parses`). END-TO-END (funding fixed, play+replay, `guard_pass_charge_hole_spec.rs::q01_aliased_join_commits_uncharged` + `…_enforces_the_guard…` + `…_probe_aliasing`): the aliasing is genuine (a single-bind guarded receive on the aliased channel commits on the persistent datum), but the inner two-binds-on-one-channel join does NOT reach a commit — `@"hole-done"` stays empty for both a true and a false guard; only the outer a&b join commits. `guard_arrival=0`, `guard_charges=0` (the pass refused the same-datum candidate and priced nothing; cf. a normal guarded COMM where `guard_arrival=1`). So the uncharged end-to-end COMM Q-01 predicts is NOT reproduced through a rholang source path: the pass's refusal appears to also keep the inner COMM from committing, so there is nothing charged AND nothing committed. The function-level asymmetry (dfs admits in isolation) stands as latent. If a direct RSpace-level drive (install a [c,c] consume, produce a persistent datum) ever reaches a committed uncharged COMM, the fix belongs in the pass: relax `is_candidate`'s distinct-index rule to admit a shared PERSISTENT datum (mirroring `dfs_over_matches`), so the pass prices the guard the search would commit — not a change in the search. | R3 | mechanism confirmed; end-to-end COMM not reproduced; latent |
| R-01 | C (for R) | search charge | R's quadratic guard charge REPRODUCED (`f1r3lang_opt_r_runtime.rs::work_of_a_guarded_receive_by_candidates_and_term_size`, 65-constructor data: guard phlo 51,963 / 381,701 / 4,338,373 at N=1/4/16) and settled in play and replay on this branch (`opt_p_guard_charge_scaling_spec.rs`, play==replay charge identical; guard delta ~6x per doubling of N). Classification (refined against the formula in P-004.md): the guard term `SearchWork::of_guard.bytes = receives·combinations·(guard.size + total_size·(references+1))` is quadratic in the channel data count N because the product `combinations·total_size = N·(N·d)` carries BOTH (b) *one decision priced at the whole channel* — `per_eval` uses `total_size`, the summed bytes of every datum on the channels, not the candidate's own bound bytes — and (a) *every candidate charged* — `combinations` counts all candidates, not only those new with the arrival. Principally (b) via the `total_size` factor, compounded by (a). (My earlier "not (b)" was wrong: `per_eval` does scale with the channel.) Diverges from the by-arrival intent; allocations and the non-guard `of(...)` part stay linear. Billed to the running deploy, not a seal. See P-004.md for the by-arrival form, the four rows, who pays, replay, and the golden root. | R3 | confirmed; needs a ruling |

## Counters

The counter API is `shared::rust::perf_counters` behind the `perf-counters`
cargo feature of `shared` (commit 5f5a4804), off by default, no call sites.
Sessions add call sites only in their own layer: Q in rspace++ and the
reducer; R in the f1r3lang data path; S in install, the checker, the gate
and settlement. A tenth counter is added only by asking Session C; nobody
else edits `perf_counters.rs`.

Second counter batch (commit on this branch), added at Q's and S's request:
`guard_arrival` and `guard_search` (guard decisions in the pass vs the
search — the split Q needs for the two-decisions-per-guard-COMM it counts in
W5), `datum_clone`/`datum_clone_bytes`, `cont_clone`/`cont_clone_bytes`,
`history_read`, `charge_made`, `term_reflect`, `rule_attempt`, `price_call`,
`source_compile`, `where_check`. `guard_eval` stays where Q placed it.
