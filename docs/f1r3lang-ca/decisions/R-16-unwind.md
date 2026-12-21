# R-16-unwind decisions

Base: `f1r3lang-ca/integration` at `f00523f5`. Session R. For review by
Session S; Session D merges.

This file cites no Glossary anchors. The STE Check and the reference
checker were not run.

## The gap

`theory_check::within` and `theory_check::as_skeleton` each set a
thread-local, ran a closure, and put the old value back after it. Neither
restored on unwind. The interpreter compiles every deploy inside `within`.
When the Rholang parser panicked there (inherited bugs RR-01, RR-02,
CA-21), the theory check stayed active on that thread, bound to the store
of the runtime that panicked, and every later `within` on the thread put
the stale value back when it ended.

Admission (`interpreter_util::mk_term`) and the gate (`gate_term`) compile
without `within` and rely on the compiler answering
`TypedChannelNotYetChecked`.

## What was run on the unfixed code

Casper level, one thread, a test node with Monoid installed by a block;
the panic raised by `RuntimeManager::play_exploratory_deploy` with each
of the two sources:

| | before the panic | after it |
|---|---|---|
| `theory_check::is_active()` | false | **true** |
| a deploy at an installed theory, at admission | admitted | admitted |
| a deploy at a theory that is not installed, at admission | admitted | **refused** as a parsing error |
| gate delta of `new s : Monoid in { Nil }` | 90,000 | **409** |
| gate delta of the other two deploys | 90,000 | 90,000 |

So an exploratory deploy does set the context (asked by the manager;
confirmed by running), admission changes, and the gate changes: the
deploy that only declares a typed channel was compiled against the stale
store, got a static bound, and was committed 409 where a clean thread
commits the full limit. In this harness the deployer's wallet is not
funded for the gate, so all entries are refused for funds; the delta is
what differs.

## What was built

1. `within`: a guard whose `Drop` puts the previous context back. The
   closure's result is returned directly.
2. `as_skeleton`: the same for the skeleton flag.

Nothing else in `theory_check.rs` is changed. On the normal path the order
of effects is as before: the closure runs, then the value is restored.

## Tests

- `rholang/tests/f1r3lang_unwind_spec.rs`
  - `a_caught_panic_in_the_compile_step_leaves_the_theory_check_as_it_was`:
    after a caught panic in `evaluate`, for each source, `is_active()` is
    false and programs with a typed channel compile to
    `TypedChannelNotYetChecked` again.
  - `a_panic_inside_within_or_as_skeleton_restores_the_previous_value`:
    the two functions directly, nested.
- `casper/tests/batch1/f1r3lang_unwind_spec.rs`, registered in
  `casper/tests/batch1/mod.rs`:
  `typed_deploys_are_admitted_and_gated_the_same_after_a_panicking_one_on_the_thread`.
  The table above, with every row equal before and after.

All three fail on `f00523f5` and pass with the change.

Run on the branch, feature `f1r3lang-ddl`: `sort_check_spec` (39),
`theory_check_spec` (33), `f1r3lang_where_e2e` (18),
`f1r3lang_theory_install` (21), `f1r3lang_unwind_spec` (2); in the casper
crate (`RUST_MIN_STACK=8388608`, `--test mod`) the new test, the four
tests of `f1r3lang_end_to_end_spec` that the filter selects, and
`direct_deploy_refuses_a_term_the_parser_panics_on_without_persisting_it`
(7 in all). `cargo check -p rholang` with the feature off is clean. No
other casper test and no node test was run.

## Others of the same shape, listed and not changed

Searched: every `thread_local!` in `rholang/src`, `casper/src` and
`models/src`, and statics in the compiler, the v6 gate and admission.

Set and restored around a closure with no guard:

| where | what | can a parser panic strand it? |
|---|---|---|
| `compiler/normalizer/cost_accounting/elaborate.rs`, `within` | `ELABORATION`: the seal origin, **the deployer**, and whether to elaborate | **yes**: `source_to_adt_elaborated` and `source_to_adt_explicit` call the parser inside it. Not behind the f1r3lang feature |
| `compiler/theory_check.rs`, `with_source` | `SOURCE` | no: it wraps normalization, after the parse. A panic in normalization would |
| `compiler/theory_check.rs`, `collecting_term_variables` | `TERM_VARIABLES` | no; a panic in normalization would |
| `compiler/theory_check.rs`, `collecting_equalities` | `MUST_BE_EQUAL` | no; a panic in normalization would |
| `compiler/where_check.rs`, `with_lowered` | `LOWERED` | no; a panic in normalization would |

**`ELABORATION` is the one that matters.** It is the same defect in the
cost-accounting compiler. A later plain compile on the thread, which is
what admission and the gate do, would find a stale elaboration and, if its
`pass` flag is set, elaborate the deploy with another deploy's deployer.
Read, not run: in the exploratory path of my test it is not left set
(`elaboration_left_set=false`, printed by the casper test), so that path
compiles without elaboration. The path that compiles with it is the
execution of a block's deploy. I did not raise a panic on that path.

Later: this was run and fixed in [R-17-elaborate](R-17-elaborate.md). The
reading above is corrected there: block execution does not strand it, and
the consequence is refusal, not a wrong deployer.

Already guarded by a `Drop`: `NESTING` in `compiler/normalize.rs` and
`EVALUATION_DEPTH` in `reduce.rs`.

Statics: the parser-image and logic-image caches and the sort-order cache
are behind `std::sync::Mutex`es that recover from poisoning
(`unwrap_or_else(|poisoned| poisoned.into_inner())`). Nothing to list.

## Not done

- No change to the parser, to admission or to `gate_term`.
- No test of the gate with a funded wallet. The delta shows the
  difference; an admitted entry would show it more plainly.
- The lowering half of what a panic in normalization could strand was not
  tried: I have no input that makes the normalizer panic.
