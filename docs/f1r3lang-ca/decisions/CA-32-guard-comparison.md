# CA-32: an expression guard orders every kind the reducer orders

Session Q, 2026-12-21. Branch `f1r3lang-ca/G-5-guard-comparison`, from
`ground-integration-2` at `b7cd80da9`.

This log cites no Glossary anchors. The STE Check and the reference checker
were not run.

## The ruling

An expression guard must order every kind that the reducer orders. The
guard's evaluator is `rho-pure-eval`. Its `cmp_binop` knew Int, Bool and
String only. The crate depends on `models` and cannot call `rholang`.

## What was built

- **The evaluator's meter has one more method.** `Meter::ordered(order,
  left, right) -> Result<Ordered, Stopped>` in `rho-pure-eval/src/meter.rs`.
  `Order` is `Lt`, `Lte`, `Gt`, `Gte`. `Ordered` is `Holds(bool)`,
  `NotDefined` or `NotProvided`. The default gives `NotProvided`.
- **`cmp_binop` asks the meter first.** `Holds` is the answer. `NotDefined`
  is the operator error the evaluator already gives, so the guard does not
  hold. `NotProvided` goes on to the evaluator's own three kinds, as before.
- **The guard's meter answers with the reducer's comparison.**
  `Schedule::ordered` in `rholang/src/rust/interpreter/guard.rs` calls
  `comparison::ordered`, the function the reducer calls. The charge that
  function asks for is added to the guard's spent phlo under the guard's
  budget. A charge past the budget stops the evaluation, as any other work
  does.

One definition: the table of kinds is in `comparison::ordered` and the
reducer and the guard both call it. The charge is the reducer's: 3 phlo for
a fixed-width kind, and the string, big integer and big rational charges by
length.

## What it does not change

- **Equality.** `==` and `!=` in a guard keep the evaluator's own
  `eq_binop` and its price. That price holds the substitution with the
  equality check in one charge, which the reducer charges as two. Moving it
  to `comparison::equal` would move every pinned equality charge. Accepted
  by the manager on 2026-12-22. The verdicts are shown to be the reducer's
  in "Equality against the reducer".
- **A legacy guard.** A continuation stored without `guard_collections`
  keeps the old reading: its meter gives `NotProvided`, so it orders Int,
  Bool and String only. A stored guard's verdict must not change under
  replay of an old block. Accepted by the manager on 2026-12-22.
- **Arithmetic and methods.** See "Run, not fixed".
  Arithmetic and `++` were ruled on 2026-12-22 and are built on
  `f1r3lang-ca/G-6-guard-operators`: see
  [G-6: a guard has the reducer's binary operators](G-6-guard-operators.md).

## The guard of a `match` case

Added 2026-12-22. The reducer evaluates the guard of a `match` case with
the evaluator too. With seal records on it used the evaluator's own
`Evaluating` meter, which orders three kinds.

- It now uses `guard::CaseGuard`, a meter in `rholang`. Its `ordered` calls
  `comparison::ordered`, the same function.
- **It charges nothing, as before.** The guard of a `match` case made no
  charge for any work before this change, and it makes none now. The meter
  takes the comparison's charge and drops it. **This is a choice of this
  session.** "The same meter" could also mean the receive guard's meter,
  which charges. That would put a charge on every guarded `match` case that
  has none today, and move every pinned cost of such a program. Say if the
  case guard must be charged.
- With seal records off the reducer still calls `rho_pure_eval::eval`, with
  no meter: three kinds, as before.

## Tests

`rholang/tests/guard_comparison_spec.rs`, 22 tests. The harness is Session
S's, from `s_expression_guards.rs` at `3d7a5f39`. Each case is one receive
on a typed channel with a `where` guard, played and replayed, with the
errors, the phlo of the seals, the phlo in all and the post-state root
compared.

The install deploy in these tests does not wait for its answer, so the
tests do not have the racing pair of the 88-phlo difference.

1. **Thirteen kinds, one test each:** Int, Bool, String, Int32, UInt8,
   UInt16, UInt32, UInt64, BigInt, BigRat, FixedPoint, Float64, Float32.
   S's probe had eleven; UInt16 and UInt32 are added. For each kind, all six
   comparators on three pairs (low and high, low and low, high and low), and
   the negation of each: 36 deploys. The receive fires exactly when the
   comparison holds. No deploy has an error. Each guard is charged one time
   and is not starved.
2. **Two scales of a fixed point.** The four order comparators and their
   negations do not hold. The comparison is charged: 14 phlo. `==` does not
   hold and `!=` holds.
3. **Two kinds.** Six pairs, the two values bound from a plain channel so that neither kind is known when the guard is compiled. The comparison and its negation do not hold.
   No comparison is charged: 22 phlo, the two variables only. One kind on both sides is 25.

Uri and ByteArray are not ordered by the reducer. A Uri has no carrier
spelling and a ByteArray has no literal, so no hole of those kinds was
tested here. The function refuses them, with no charge, in
`comparison_spec.rs`.

4. **The guard of a `match` case, thirteen kinds.** The same table as 1:
   all six comparators on three pairs and the negation of each, 36 deploys a
   kind. The guarded case is taken exactly when the comparison holds; when
   it is not, the next case is taken.
5. **The guard of a `match` case, two scales and two kinds.** Seven pairs,
   the four order comparators and their negations. The guarded case is not
   taken.

### Equality against the reducer

Three tests. Each pair of values is sent on a plain channel to
`for (@a, @b <- ch where a == b)`, and again with `a != b`. The same deploy
pair also sends `L == R` and `L != R` to the reducer. The test asserts the
guard holds exactly when the reducer gives true. The values are made by the
reducer, so a byte array, a Uri and a float that is not a number can be
operands.

6. **The fifteen kinds** of Session R's `ground_ordering_spec`: low and low,
   low and high, high and low. Uri and ByteArray are in.
7. **Two scales, two kinds, signed zero, not a number.** 14 pairs. Minus
   zero and zero are not equal, in a guard and in the reducer. A float that
   is not a number is equal to nothing, itself included, and `!=` holds. Two
   scales of a fixed point are not equal, alone and inside a list.
8. **The 55 pairs of R's `ground_value_encoding_spec`** (at `0a2f7777c`): a
   value made at run time and the same value written. `==` holds and `!=`
   does not, in a guard and in the reducer.

No pair gave a verdict in a guard that the reducer does not give.

### Today's behaviour, pinned (TD-52)

Two tests, named `td_52_today_…`. They pin the table of "Run, not fixed"
below. When arithmetic on the other kinds or a method call is made to work
in a guard, these tests must change.

### The charges, pinned

One guard `a OP literal`, with `a` bound from the term.

| Kind | Order comparators | `==`, `!=` |
| --- | --- | --- |
| Int, Bool | 14 | 23 |
| String (2 characters) | 16 | 29 |
| Int32, UInt8, UInt16, UInt32, UInt64 | 14 | 26 |
| BigInt | 14 | 29 |
| BigRat | 14 | 44 |
| FixedPoint, one scale | 14 | 42 or 41 |
| Float64 | 14 | 47 |
| Float32 | 14 | 35 |

14 is 11 for the variable and 3 for the comparison. 16 is 11 and the string
comparison of two characters.

## Pinned guard charges that move

- **No test that was on the branch fails.** `guard_replay_spec`,
  `guard_seal_spec`, `guard_arrival_spec`, `guard_replay_commit_spec`,
  `where_condition_spec`, `f1r3lang_where_e2e`, `f1r3lang_where_binders`
  and the `rholang` library tests pass with no change. Their guards order
  Int, Bool and String, and those charges are the same: the function asks
  for the charge the evaluator asked for.
- **Session R's `expression_guard_fixed_point_spec.rs`** (from
  `G-1-ground-leaves` at `cbf963d72`) is brought to this branch. Its third
  test pinned the gap by name:
  `today_an_ordering_comparison_of_fixed_points_of_one_scale_does_not_hold_either_nor_does_its_negation`.
  It is now
  `an_ordering_comparison_of_fixed_points_of_one_scale_holds_as_the_reducer_orders_them`.
  The six cases fire as the reducer orders them, and the charge is pinned at
  14. R's test did not pin the old amount. R's other two tests pass with no
  change.
- **What moves and was not pinned anywhere.** An order comparison in a
  guard on Int32, UInt8, UInt16, UInt32, UInt64, BigInt, BigRat, FixedPoint,
  Float64 or Float32 was an operator error: the guard did not hold and no
  comparison was charged. It is now decided, and the comparison is charged.
  For the guards above that is 11 before and 14 after. The 11 was not
  measured on the old build; it is the charge the unchanged two-kinds case
  gives. Two scales of a fixed point also go from 11 to 14, because the
  reducer charges before it finds the scales differ.

## Run, not fixed

Each line is one guard on a hole of the kind, played and replayed. No deploy
had an error.

| Guard | Fired | Charge |
| --- | --- | --- |
| Int: `a + 1 > 3` | yes | 17 |
| Int: `a - 1 < 3` | yes | 17 |
| Int32: `a + 1i32 > 3i32` | no | 11 |
| Int32: `a * 2i32 > 3i32` | no | 11 |
| Int32: `a + 1i32 == 4i32` | no | 11 |
| BigInt: `a + 1n > 3n` | no | 11 |
| BigInt: `a * 2n > 3n` | no | 11 |
| Float64: `a + 1.0f64 > 2.0f64` | no | 11 |
| Float64: `a / 2.0f64 < 1.0f64` | no | 11 |
| `"ab".hexToBytes() == "ab".hexToBytes()` | no | 0 |
| `a == 3 and "ab".hexToBytes() == "ab".hexToBytes()` | no | 23 |

- **Arithmetic in a guard is Int only.** On Int32, BigInt and Float64 the
  guard does not hold, with the variable charged and nothing else. Each of
  these is true in the reducer.
- **A method call in a guard does not evaluate.** The byte-array equality
  does not hold, at no charge. The evaluator has no method calls.
- **So a float that is not a number cannot be made in a guard today.**
  `0.0f64 / 0.0f64` is arithmetic on a float.

These are now pinned by the two `td_52_today_…` tests.

## Checks

Debug build, feature `f1r3lang-ddl` on.

| Tests | Result |
| --- | --- |
| `rho-pure-eval` | 41 passed |
| `rholang` library tests | 1,575 passed, 3 ignored |
| `guard_comparison_spec` | 22 passed |
| `expression_guard_fixed_point_spec` | 3 passed |
| `comparison_spec` | 5 passed |
| `guard_replay_spec` | 16 passed |
| `guard_seal_spec` | 17 passed |
| `guard_arrival_spec` | 7 passed |
| `guard_replay_commit_spec` | 3 passed |
| `seal_record_spec` | 20 passed |
| `where_condition_spec` | 8 passed |
| `where_examples_compile` | 5 passed |
| `f1r3lang_where_binders` | 5 passed |
| `f1r3lang_where_e2e` | 18 passed, one run |
| `reduce_spec` | 119 passed |
| `interpreter_spec` | 7 passed |
| `cost_syntax_spec` | 4 passed |

`cargo check -p rholang` with the feature off builds. Not run: the other
`rholang` integration tests, any `casper` test, the node.

## Limits

- R's fixed-point spec installs its theory with a deploy that waits for the
  answer. It can fail on "phlo in all on replay, deploy 1" by 88, for the
  reason reported apart from this record. It passed in the run above.
- `casper` was not built on this branch. `Meter` has a new method with a
  default, so an implementation elsewhere still compiles; none was found
  outside `rholang` and `rho-pure-eval`.
