# G-6: a guard has the reducer's binary operators

Session Q, 2026-12-22. Branch `f1r3lang-ca/G-6-guard-operators`, from
`ground-integration-2` at `9ed380ba1`.

This log cites no Glossary anchors. The STE Check and the reference checker
were not run.

## The ruling

Meredith, 2026-12-22, 06:51. It replaces TD-52 as it stood.

- **A.** A guard gets the reducer's binary operators: arithmetic on every
  numeric kind, and `++` on lists and strings. The route is the route of
  CA-32: handed in through the evaluator's meter, one definition, the
  reducer's charge.
- **B.** A guard that holds an operation the evaluator still cannot perform
  is refused at compile, by name. Session S builds B.

This branch builds A.

## The example

The acceptance test is this receive, on a plain channel:

```
for (@((a, b), coll) <- chan where (a ++ b ++ coll) == targetColl) { P }
```

`rholang/tests/guard_comparison_spec.rs` holds it four times in full, with
the send and the target written out: `THE_EXAMPLE_ON_LISTS_TRUE`,
`THE_EXAMPLE_ON_LISTS_FALSE`, `THE_EXAMPLE_ON_STRINGS_TRUE`,
`THE_EXAMPLE_ON_STRINGS_FALSE`.

| Case | Before (commit `07ef3a69a`) | Now |
| --- | --- | --- |
| Lists, equality true | does not fire, charge 0 | fires, charge 223 |
| Lists, equality false | does not fire, charge 0 | does not fire, charge 223 |
| Strings, equality true | does not fire, charge 0 | fires, charge 93 |
| Strings, equality false | does not fire, charge 0 | does not fire, charge 93 |

Play and replay agree in each case: the harness asserts the seals' phlo,
the phlo in all and the post-state root. A second test,
`the_receive_of_the_example_stays_when_the_equality_is_false_and_fires_on_a_later_send`,
shows that the receive stays after a send that fails the guard and fires
on a later send that passes it.

## What was built

- **The reducer's operators are one function.**
  `rholang/src/rust/interpreter/operation.rs` has
  `operate(operator, left, right, charge)`. `Operator` is `Plus`, `Minus`,
  `Mult`, `Div`, `Mod`, `PlusPlus`. The bodies are the reducer's own match
  arms, moved by a script with `self.cost.charge` replaced by the `charge`
  argument. The reducer's six arms now call `operate`.
- **Four cases stay in the reducer.** The reducer performs them with a
  method of its own, which needs the reducer: `+` with a set on the left,
  `-` with a set or a map on the left, `++` on two sets, `++` on two maps.
  For these `operate` gives `Operated::ByMethod(left, right)` and the
  reducer runs its method as before.
- **The evaluator's meter has two more methods**, in
  `rho-pure-eval/src/meter.rs`. `operated(operation, left, right)` gives
  `Value`, `NotDefined` or `NotProvided`. `concatenates()` says whether
  `++` is provided and takes the charge of the call. The defaults give
  `NotProvided` and `false`.
- **The evaluator asks the meter first.** For `+ - * / %` it evaluates the
  two operands and calls `operated`. `Value` is the answer. `NotDefined` is
  the operator error, so the guard does not hold. `NotProvided` goes on to
  the evaluator's own Int arithmetic, as before. For `++` it calls
  `concatenates` before the operands, because the reducer charges the call
  of `++` before it evaluates the operands.
- **The guard's meter answers with `operate`.** `Schedule::operated` in
  `rholang/src/rust/interpreter/guard.rs` adds each charge that `operate`
  asks for to the guard's spent phlo, under the guard's budget.
- **The count of variable references follows `++`.**
  `variable_references_with` now counts the operands of `++` for a guard
  with the new reading. The search charge uses that count.

## The reducer is not changed in what it computes

The reducer's results, errors and charges are the same. Run, on this
branch: `reduce_spec` 119 passed, `numeric_types_spec` 42,
`rholang_numeric_eval_spec` 25, `fixed_point_scale_spec` 3 (1 ignored),
`ground_ordering_spec` 2, `comparison_spec` 5, the rholang library tests
1,575 (3 ignored).

`rholang/tests/operation_spec.rs` compares the function with the reducer:

- **Every operator on every pair of 20 values**, one of each kind and two
  scales of fixed point: 2,400 cases. The function gives the reducer's
  value or an error where the reducer gives an error, and each charge the
  function makes is a charge the reducer makes.
- **The pairs that have a value** are the same kind on both sides: the five
  arithmetic operators on the eleven numeric kinds, less `%` on the two
  floats, and `++` on String, ByteArray and List.
- **Overflow, a zero divisor and empty operands**: 24 cases.

## The charge of each operator

This is the operator's own charge, from
`the_charge_of_each_operator_on_each_numeric_kind`.

| Kind | `+` | `-` | `*` | `/` | `%` |
| --- | --- | --- | --- | --- | --- |
| Int, Int32, UInt8, UInt16, UInt32, UInt64 | 3 | 3 | 9 | 9 | 9 |
| Float64, Float32 | 3 | 3 | 9 | 9 | error, no charge |
| FixedPoint, one scale, two-byte values | 3 | 3 | 9 | 9 | 9 |
| BigInt, nine-byte values | 10 | 10 | 81 | 81 | 81 |
| BigRat, one-byte parts | 5 | 5 | 9 | 9 | 0 |

The big integer, big rational and fixed point charges are by length, as in
the reducer. The reducer makes no charge for `%` on big rationals.

`++` charges 3 for the call, then the reducer's append charge: by the two
lengths for strings and byte arrays, by the length of the left list for
lists.

## The charge of a whole guard

Pinned in `guard_comparison_spec.rs`. The guard is `(a OP b) == r` on a
plain channel that binds `a`, `b` and `r`, with 7 and 2 of the kind. The
send computes `r` in the reducer, so the test also shows that the guard's
value is the reducer's value.

| Kind | `+` | `-` | `*` | `/` | `%` |
| --- | --- | --- | --- | --- | --- |
| Int | 48 | 48 | 54 | 54 | 54 |
| Int32 and the four unsigned widths | 51 | 51 | 57 | 57 | 57 |
| BigInt | 54 | 54 | 60 | 60 | 60 |
| BigRat | 71 | 71 | 75 | 75 | 66 |
| FixedPoint | 69 | 69 | 75 | 75 | 72 |
| Float64 | 72 | 72 | 78 | 78 | does not hold, 22 |
| Float32 | 60 | 60 | 66 | 66 | does not hold, 22 |

The 22 is the two variables. The reducer gives an error for `%` on a
float before any charge.

## Pinned charges that moved

All are in `guard_comparison_spec.rs`. No pinned value moved in any other
suite that was run.

- **The TD-52 arithmetic test is replaced**, as the ruling says.
  `td_52_today_arithmetic_in_a_guard_is_done_on_int_only` is now
  `arithmetic_in_a_guard_on_a_typed_channel_is_done_on_the_kind_of_the_hole`.

  | Guard | Before | Now |
  | --- | --- | --- |
  | Int, `a + 1 > 3` and `a - 1 < 3` | holds, 17 | holds, 17 |
  | Int32, `a + 1i32 > 3i32` | does not hold, 11 | holds, 17 |
  | Int32, `a * 2i32 > 3i32` | does not hold, 11 | holds, 23 |
  | Int32, `a + 1i32 == 4i32` | does not hold, 11 | holds, 29 |
  | BigInt, `a + 1n > 3n` | does not hold, 11 | holds, 17 |
  | BigInt, `a * 2n > 3n` | does not hold, 11 | holds, 23 |
  | Float64, `a + 1.0f64 > 2.0f64` | does not hold, 11 | holds, 17 |
  | Float64, `a / 2.0f64 < 1.0f64` | does not hold, 11 | holds, 23 |

- **The collection tests of commit `07ef3a69a`.** The example moved as the
  table above shows. In the test of the parts, `(a ++ b ++ coll) ==
  [1, 2, 3]` moved from 0 to 185, `(a ++ b) == [1, 2]` from 0 to 124 and
  the string form from 0 to 79, and each now holds.
- **Not moved:** every ordering and equality pin of CA-32, the two
  collection-equality pins (113 and 102; maps 209 and 197), and the two
  method tests of TD-52, which keep their names and their values.

## One change for Int

The evaluator's own Int arithmetic refused an overflow of `+` and `-`.
The reducer wraps for `+` and `-` on Int and on the fixed widths, and
gives an error for an overflow of `*`. A guard with the new reading now
gives the reducer's answer: `9223372036854775807 + 1 < 0` holds. The charge
is the same. A guard with the old reading keeps the refusal.

## Errors

An error stops the whole guard (TD-51). The guard does not hold, and the
work done before the error is charged. Pinned in
`an_error_in_an_operation_stops_the_whole_guard_and_what_was_done_is_charged`:

- **Two scales of fixed point:** does not hold, 22. The reducer refuses
  before the charge.
- **A zero divisor** on Int, Int32 and BigInt: does not hold, 31. The
  reducer charges the division and then refuses.
- **Two kinds:** does not hold, 22. The reducer's answer is an error.
- **`or true` after an error does not hold.** The evaluator evaluates both
  sides of `or` and `and`. `true or (a / b) == a` with a zero `b` does not
  hold. This was so before this change.
- **Division of a float by zero is not an error.** It is the reducer's
  infinity, and `(a / b) > a` holds.

## The guard of a `match` case

`guard::CaseGuard` has the same two methods and calls `operate`. It charges
nothing, as today. Two tests:
`the_guard_of_a_match_case_does_arithmetic_on_every_numeric_kind` (eleven
kinds, five operators, equal and not equal) and
`the_guard_of_a_match_case_concatenates_and_an_error_stops_it`, which also
holds the example as a case.

## A guard stored before this change

A continuation stored without `guard_collections` keeps the old reading,
as for CA-32. Its meter gives `NotProvided` and `false`: arithmetic is
done on Int only, with the old overflow refusal, and `++` is refused before
its operands are evaluated, at charge 0.
`a_guard_stored_before_the_operators_keeps_the_old_reading` in
`operation_spec.rs` decides eight guards with both readings.

A guard stored with `guard_collections` before this change takes the new
reading. This is the same line that CA-32 drew.

## What the evaluator still cannot perform

For Session S, for B. The first list is by the form of the expression, so
the compiler can see it. The names are the evaluator's.

| Written | Evaluator's name | In a guard today |
| --- | --- | --- |
| A method call, `x.f(...)` | `EMethodBody` | does not hold, no charge for it |
| `p matches q` | `EMatchesBody` | does not hold |
| `a %% b` | `EPercentPercentBody` | does not hold, 0 |
| `a -- b` | `EMinusMinusBody` | does not hold, 0 |
| A path map or a zipper | `EPathmapBody`, `EZipperBody` | does not hold |
| A lambda, an application, a Pi type | `ELambdaBody`, `EAppBody`, `EPiBody` | does not hold |

The second list is by the kind of the operands, which the compiler knows
only where the kinds are known. The operator itself is one the evaluator
performs on other kinds.

| Written | Why | In a guard today |
| --- | --- | --- |
| `set + element` | the reducer uses its `add` method | does not hold; the operands are charged |
| `set - element`, `map - key` | the reducer uses its `delete` method | does not hold; the operands are charged |
| `set ++ set`, `map ++ map` | the reducer uses its `union` method | does not hold; the call and the operands are charged |
| Unary minus on a kind other than Int | the ruling names binary operators | does not hold |

Unary minus on Int32, the floats and the big kinds is in the reducer and
not in the evaluator. It was not built, because the ruling names binary
operators.

## Beyond the words of the ruling

- **`++` on two byte arrays** is performed. It is in the reducer's arm
  with strings and lists and needs no method. The ruling names lists and
  strings.

## Checks

Run on this branch with the feature `f1r3lang-ddl`:

- `guard_comparison_spec`: 32 passed.
- `operation_spec`: 4 passed.
- `rho-pure-eval`: 41 passed.
- The rholang library tests: 1,575 passed, 3 ignored.
- `reduce_spec` 119, `comparison_spec` 5,
  `expression_guard_fixed_point_spec` 3, `guard_replay_spec` 16,
  `guard_seal_spec` 17, `guard_arrival_spec` 7,
  `guard_replay_commit_spec` 3, `seal_record_spec` 20,
  `where_condition_spec` 8, `where_examples_compile` 5,
  `f1r3lang_where_binders` 5, `f1r3lang_where_e2e` 18,
  `interpreter_spec` 7, `cost_syntax_spec` 4, `ground_ordering_spec` 2,
  `fixed_point_scale_spec` 3 (1 ignored), `numeric_types_spec` 42,
  `rholang_numeric_eval_spec` 25.
- The combined rholang test target `mod`, which holds the cost accounting
  spec: 439 passed, 1 ignored.
- `cargo check -p rholang` with the feature off builds.

Not run: the casper tests and the node.
