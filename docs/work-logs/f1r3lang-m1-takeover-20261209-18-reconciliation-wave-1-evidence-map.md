> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> Author: the tracker lane (a briefed subagent of the takeover session that reads the tracker and the repositories and writes only scratch files and one progress note). The text is the report of that subagent.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Report received on 2026-12-09. No tracker status changed. Verdicts use census g1y; the G1 gate decides the closures.

The evidence map for reconciliation wave 1 is finished, continuing the previous agent's work (group 80, source publication, was the last one). It has 56 rows (52 class E, 4 class U) and 0 problems in the build check. Verdicts use census g1y.

**Verdicts by group** (close / close-after-gate / not-E / old-base):
- regex-application: 0 / 5 / 2 / 0 (7 E)
- node-frontend: 0 / 2 / 5 / 0 (5 E; U: 9866, 12019)
- guards-projections-host-profiles: 0 / 9 / 10 / 0 (18 E; U: 9096)
- lookahead-authored-execution: 2 / 2 / 5 / 0 (8 E; U: 8997)
- registry: 0 / 0 / 1 / 0 (1 E)
- mike-syntax: 0 / 0 / 1 / 0 (12367)
- cost-merge-independent: 0 / 1 / 5 / 1 (7 E)
- source-publication: 0 / 5 / 0 / 0 (14792, 14804, 14805, 14809, 14810)
- **Total: 2 / 24 / 29 / 1**

**Closable in this wave (after the gate):** 15 leaves: 8372, 8408, 8409, 8997, 9059, 9299, 9300, 12027, 12029, 12040, 14792, 14804, 14805, 14809, 14810. Parents 14785, 14586, 14525 and 12364 then close, but only by tree structure; I did not check their own acceptance text (14586's text, for example, asks for producer-to-caller refusal, cancellation and no-partial-input cases).

**Two things to watch:**
- **One build decides a chain of closures.** 14805 and 14809 rest on the macros integration target `owned_engine_parity`, which failed to compile in R11 (note 32260) and R14. No gate has built an integration target since. 14809 also cites `scripts/verify-declared-map-consumers.sh`, which has never run. If that target fails, 14805, 14809, 14792, the four parents, 8997 and 12027 all stay open.
- **Commit points rest on R2.** 14792 point 9, 14804 point 8, 14805 point 8, 14809 point 9, 14810 point 7 and 9973 point 6 demand a completion commit. I counted the shared gate commit R2 (D4) as their evidence, which makes those leaves close-after-gate. If you read D4 as leaving those demands in force, they become not-E. To support this I added a `closure()` helper to `work/build.py` and two notes to the markdown.

**Class-E counts:** every group matches the plan (7/5/18/8/1/1/7/5). Points behind the numbers:
- 9973 is not a leaf: it is the parent of 10060 (triage), which holds 12081, 12082 and 12083.
- Lookahead: the U leaf is 8997 and 9001 is E.
- 12080 is old-base because its text names the CostSig/CostStack dummies; without that clause it would be not-E.
- 9973 uses the Cost(Rho) grammar without naming CostSig or CostStack, so it is flagged in `old_base_terms` but not classed old-base.

**Ten most important uncovered points:**
1. 9092 points 3, 6, 7, 8: tests for several registry records, a second Regex version, an assertion on the retrieved version, and refusal of a wrong export or version.
2. 9006 points 6, 7, 9, 11: public-route cases for exhaustion, revocation, no-match, cross-language subject and a deep term. Point 10 (replay) is an old-base clause.
3. 12041 points 3–7: node tests for an undetermined guard, revocation before COMM, cancellation, rollback, plus a lock review.
4. 9001 point 4: cancellation is real work, since the provider passes `never_cancelled` (`installed_provider.rs:47`, `:133`). The D11 amendment of point 3 (replay) is not recorded.
5. 8377 points 4, 5, 7: on the public node path, a stale capability, the source/import/parser limits, and a deep term.
6. 8375 points 2, 3: a test per enabled legacy route, and refusal traces for the LSP, deploy and web handlers.
7. 12367 point 9: the 15 P13 properties in `RewriteGraphLevelClosure.json` are planned with no test functions, and 4 level-evidence rows have no Rust at all.
8. The HostProfileLifecycle law-to-test mapping document: it alone would close 12063 and 12069, and 12062, 12065 and 12068 also need it.
9. Owner decisions on 12081 point 2 (repeated bindings) and 12082 points 1 and 6 (existential matcher; no limit or typed refusal).
10. Revision documents that can only exist after the gate commits: 8357 point 7, 8376 point 7, 9062 point 9.

**Failing evidence:** 13 cited tests fail in g1y, and 12 of them are covered by your repair. The one kept failure, `compiled_compound_provider_binds_exact_typed_inverse_roster`, blocks 12068.

The one progress note is recorded on `mettail-milestone-node-regex` (id 32580, agent `claude-m1-tracker-lane`). No tracker status or repository changed, and no build ran. pgmcp worked throughout. Backups of the previous outputs are in `[SCRATCHPAD]/reconcile-w1/work/backup-before-group80-20261209T103009Z/`.

Files are in [SCRATCHPAD]/reconcile-w1:
- evidence-map.json
- evidence-map.md
- failing-evidence.txt
