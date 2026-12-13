# T-2c decisions (f1r3node-rust): foreign-language terms are refused

Branch `f1r3lang-ca/T-2c` from `f1r3lang-ca/integration` at `347bf425`
(integration after merging `P1-ddl-dep` and `T-1`).

1. **Parser pin.** `rholang-parser` moves to rholang-rs `f1752beb`, the head
   of rholang-rs `f1r3lang-ca/integration` after T-1 and T-2b were merged.
   `Cargo.lock` changes in the three lines that name that revision.

2. **Refusal.** `normalize_match_proc` returns the new
   `InterpreterError::ForeignTermNotYetChecked { selector, ty, source_span }`
   for `Proc::ForeignTerm`. The span is the whole term. Message:
   "Foreign-language term lambda:Term (at <span>): foreign-language terms are
   not yet checked."

3. **One arm covers every position.** A term can occur as a process, after
   `@` as a name, in a receive pattern and in a where clause. All four are
   normalized through `normalize_match_proc`, so the single arm there refuses
   them all; the test exercises each.

4. **Where the node matches on `Proc`.** `normalize_match_proc` is the only
   exhaustive match on the parser's `Proc` in the workspace, and the only
   place the compiler asked for an arm. The other matches end in a wildcard
   and were read one by one:
   - `cost_accounting/elaborate.rs` rebuilds composite terms and returns
     every other term unchanged. A foreign term has no sub-terms, so it
     passes through to the refusal.
   - `cost_accounting/desugar.rs` and `pattern_guard.rs` look only for
     for-comprehensions and signed terms.
   - `ground_normalize_matcher.rs` is reached only for the literal variants
     the dispatcher sends it.
   No arm was added to those; none of them can accept or drop a foreign term.

5. **HTTP classification.** The new error sits with
   `TypedChannelNotYetChecked` among the rejected-before-execution errors:
   400 `rholang_bad_term`.

6. **Programs without foreign terms are unchanged.** The test includes a
   string literal whose text looks like a term, which must still normalize.

7. **No wire-schema change, no checking, no evaluation of guest text.**
