# G-7-guard-method-refusal: a method call in a guard is refused at compile

Session S, 2026-12-24. Branch `f1r3lang-ca/G-7-guard-method-refusal`, from
integration at `575e9d9e9`. This file cites no Glossary anchors. The STE
Check and the reference checker were not run.

## The ruling

Meredith, 22 December: a guard that holds an operation the guard's
evaluator cannot perform is refused at compile, by name. Until now such a
guard compiled and never held (TD-52). The manager, 24 December: build the
refusal of a method call, with the two accepted texts, and add no other
text.

## What is built

`compiler/guard_check.rs`. `holds_no_method` walks the guard as it is
written and refuses it if a method call is anywhere in it. The first one in
the order written is named.

- **The guard of a receive** (`for`, with `<-`, `<=` or `<<-`, one bind or
  several, joined by `&` or `;`):
  "a guard cannot evaluate the method `length`; test it in the body, or
  match the shape in the receive pattern".
- **The guard of a match case:**
  "a guard cannot evaluate the method `length`; test it in the case's body,
  or match the shape in the case's pattern".
- The error is `InterpreterError::NormalizerError`, as for cost syntax in a
  pattern (`pattern_guard.rs`), so a deploy shows
  "Normalizer error: a guard cannot evaluate the method ...". No new error
  variant was added.
- **Every method name is refused**, a name the reducer does not have too:
  the guard's evaluator has no method at all.
- **Where it is called.** In `p_input_normalizer`, in the closure that
  normalizes a written guard, and in `p_match_normalizer` before the case's
  guard is normalized. Plain rholang and typed receives go through the
  same closure. With or without the `f1r3lang-ddl` feature.
- **A where-condition is not a guard here.** On a typed receive
  `c matches (T:S`...`)` is lowered by `where_guard` and the written guard
  is not normalized, so the check does not see it. A where-condition under
  a membrane is normalized with its lowered form in place; its template is
  text, not a tree, and holds no method.
- **Not refused:** arithmetic, `++`, unary minus, comparisons, `and`, `or`,
  `not`, and a method in the body, in a pattern or in a send.

## What is not built, and why

The other forms Q's record lists as not evaluated (`matches` as a rholang
expression, `%%`, `--`, a path map, a zipper, a lambda, an application, a
Pi type, and the cases that depend on a kind) are not refused. No text for
them is accepted and the order is to add no other text. They still compile
and do not hold.

## To escalate

`"ab".hexToBytes()` is how rholang writes a byte array. A guard that
compares with one, `x == "ab".hexToBytes()`, is now refused, so a guard
cannot compare a byte array with a constant, only with another variable.
P's acceptance test `cmp_bytearray` writes this guard. Before this branch
it compiled and did not hold (the test failed at "holds"); now it is
refused at compile (the test fails at "play errors"). Whether
`hexToBytes` of a string literal in a guard is a constant the compiler
folds, or stays refused, is not decided here.

## Pinned

`rholang/tests/guard_method_refusal_spec.rs`:

- the two texts, letter for letter;
- each of the 55 methods of the reducer's table refused by name in the
  guard of an untyped receive, of a match case, and (with the feature) of
  a typed receive, there both on a variable the pattern binds and inside an
  arithmetic comparison;
- a method deeper in the guard, and the first written named;
- each form of receive;
- 13 guards without a method still compile, on a receive and on a case;
  on a typed receive three guards without a method and a where-condition
  still compile;
- a method in the body or in a send compiles.

## Run at `37b2214e`

- The whole rholang suite with `f1r3lang-ddl`: 3,122 pass, 1 fail, 72
  ignored. The one failure is Q's
  `td_52_today_a_method_call_in_a_guard_does_not_evaluate` in
  `guard_comparison_spec.rs`. It pins what this branch retires: the guard
  `"ab".hexToBytes() == "ab".hexToBytes()` compiling and not holding. It
  is Q's test and is not changed here.
- Every `.rho` and `.rhox` file of the repository (211) compiled before
  and after, not committed: none is refused by this rule.
- P's acceptance suite (`f1r3lang_ground_acceptance.rs` of `opt-T` at
  `496e59e6`, with its ignored tests, not committed): 98 pass and 8 fail;
  without the rule 97 pass and 9 fail. The eight are among the nine.
  `guard_method_call_on_collection_refused` now passes. `cmp_bytearray`
  fails both ways, for the reason under "To escalate".
- A search of every tracked `.rs`, `.rho` and `.rhox` file for a `where`
  followed by a method call found no rholang guard with one, other than
  the two above and this branch's tests.
- The build without the feature is clean; the 7 tests of the new file
  that need no theory pass without it.
