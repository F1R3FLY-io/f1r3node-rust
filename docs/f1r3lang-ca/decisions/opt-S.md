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
