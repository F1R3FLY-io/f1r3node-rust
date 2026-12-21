# opt-S decisions

1. Counts for S-01 and S-02 come from a test,
   `rholang/tests/opt_s_checker_counts.rs`, that wraps the node's engine and
   schedule and counts calls. It changes no production code. The nine
   counters have none for a term conversion or a rule attempt.
2. `guard_eval` is counted in `Formulae::check`
   (`f1r3lang_oslf.rs`): one per where-condition decided by the generated
   logic. A guard that is an ordinary expression does not pass there. If
   another session counts in `guard::decide_by`, a where-condition would be
   counted twice.
3. `matcher_call` is not placed in `NodeEngine::match_term`: the spatial
   matcher it calls is another session's file, and a count in both places
   would double.
4. S-03's count is from reading. No local probe was added outside the
   counter API. The counter asked for is `source_compile`.
5. `rholang/Cargo.toml` is not edited. The feature is turned on from the
   command line: `--features f1r3lang-ddl,shared/perf-counters`.
6. 2026-12-20, on the manager's word: the `guard_eval` call in
   `Formulae::check` is removed (item 2 is superseded). Session Q counts
   `GuardEval` in rspace++. The count returns as `where_check` when Session
   P publishes that counter; at `7e9cd2b6` it is not yet in
   `perf_counters.rs`.
7. `source_compile` will be placed in
   `Compiler::source_to_adt_with_normalizer_env`, the one function every
   compile passes through, when the counter exists.
8. Counters placed after opt-P `d7e6b6c4`, one count per call:
   - `where_check`: `Formulae::check`, once per where-condition decided.
   - `source_compile`: `Compiler::source_to_adt_with_normalizer_env`, once
     per source compiled, before the parse.
   - `rule_attempt`: `NodeEngine::match_term`, once per call.
   - `price_call`: each of the four methods of `NodeSchedule`.
   - `term_reflect`, in `f1r3lang_oslf.rs` only, at the checker's
     conversions: the candidate's subject and captures read into terms
     (`Formulae::resolve`); in `match_term` the subject turned into a
     `Par`, the pattern turned into a `Par` pattern, and each binding read
     back; in `substitute` each binding value, the template and the reduct
     read back; in `NodeSchedule::substitution` the reduct turned into a
     `Par` for its price. It counts calls, not nodes or bytes. `reflect_term`
     and `stored_term` themselves are not counted, so other callers do not
     add to it.
9. `opt_s_checker_counts.rs` checks the counters against its own wrapper
   when the feature is on: `where_check` equals the cases, `rule_attempt`
   and `price_call` equal twice the wrapper's totals (each case runs once
   through the wrapper and once through `Formulae::check`). The two tests
   of the file take one lock, so the counts are not mixed.
10. Workload S-BLOCK: `casper/tests/v6/opt_s_block_compiles_spec.rs`, tests
    `s_block_plain_deploys_compiles_per_side` and
    `s_block_deploys_with_terms_compiles_per_side`. One block of n deploys
    through `GateScreen::refused`, `BlockExecutor::execute` and
    `BlockExecutor::replay`, with `source_compile` read around each. With
    counters on it asserts the counts (n, 3n + 1, 3n + 1 plain; 2n, 5n + 1,
    5n + 1 with terms); with counters off it only checks that the blocks
    execute and replay to the same root. The two tests take one lock. The
    asserted numbers are the present behaviour, not a requirement: a change
    that removes compiles must change them.
11. The term deploy of S-BLOCK needs its theory installed in an earlier
    block; the install block is printed too.
12. Integration `37fc4f0a` is merged into opt-S, for LALR(1) admission
    (mettail-rust pinned at trunk `2dff4d0`). Counts taken before this
    merge were at integration `6b5996f4`.
13. `rholang/tests/opt_s_table_counts.rs` counts table construction. It
    calls `elaborate_theory` and `mettail_lalr::build` directly, not the
    install process, so that a refused grammar still prints. The three
    made-up families are mine. The run at the kernel-item cap is an ignored
    test, because it does about a thousand million set unions.
