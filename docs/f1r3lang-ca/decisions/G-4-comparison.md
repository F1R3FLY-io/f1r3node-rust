# G-4: rholang's comparison as a function

Session Q, 2026-12-21. Branch `f1r3lang-ca/G-4-element-check`.

This log cites no Glossary anchors. The STE Check and the reference checker
were not run.

## What was asked

Give Session R rholang's comparison as a function of two rho values and a
comparator. One definition, shared with the reducer's evaluation of an
expression. The same charge.

## What was built

`rholang/src/rust/interpreter/comparison.rs`. It is not behind a feature,
because the reducer uses it in every build.

- `Comparator`: `Lt`, `Lte`, `Gt`, `Gte`, `Eq`, `Neq`. `written()` gives the
  operator as source writes it. `orders()` is true for the first four.
- `compare(comparator, left, right, charge) -> Result<bool, InterpreterError>`.
  `left` and `right` are evaluated rho values (`&Par`). `charge` is a
  function that takes one `Cost`. The reducer passes its cost manager. A
  caller with another meter passes that meter.
- `ordered(comparator, left, right, charge)` takes two expression
  instances. `equal(comparator, left, right, charge)` takes two values.
  `compare` calls one or the other.

The reducer now calls these. The six arms of `eval_expr_to_expr_at_level`
keep the evaluation of their operands and the substitution, and give the two
values to `ordered` or `equal`. The table of kinds that was in the `relop`
closure is in `ordered` and nowhere else. `reduce.rs` is 195 lines shorter.

Four helpers of `reduce.rs` are now visible in the crate and not changed:
`compare_twos_complement_bytes`, `compare_big_rationals`,
`compare_fixed_points`, `par_contains_nan_double`.

## What it does, as the reducer did

- **Order.** Thirteen kinds are ordered: Bool, Int, String, Int32, UInt8,
  UInt16, UInt32, UInt64, BigInt, BigRat, FixedPoint, Float64, Float32. The
  two values must be of the same kind.
- **Not ordered.** Uri, ByteArray, two different kinds, a collection, a
  name: the error "Unexpected compare: … vs. …", with the same text as
  before. No charge is made.
- **Fixed point.** Two scales: the charge is made, then the error of
  `compare_fixed_points`.
- **Float.** If one side is not a number, each of the four order comparators
  gives false. Minus zero and zero are equal in order.
- **Equality.** `Eq` and `Neq` compare the two values whole, of any shape.
  A value that holds a float that is not a number is equal to nothing. Minus
  zero and zero are not equal, because the bits differ. Two scales of a
  fixed point are not equal.
- **The charge.** One charge for one comparison, taken before the result is
  worked out: `comparison` (3 phlo) for the fixed-width kinds, the string,
  big integer and big rational charges by length, `equality_check_cost` for
  `Eq` and `Neq`. If `charge` fails, the comparison stops with that error.

## One thing that the function adds

The reducer gives `ordered` what `eval_single_expr` returns, so a value that
is not one expression never reaches it. `compare` takes any value, so it
makes that check itself, with the two error texts of `eval_single_expr`. A
value that still holds an expression to evaluate is not evaluated: the
caller gives evaluated values.

## Tests

`rholang/tests/comparison_spec.rs`, 5 tests, no feature needed. The tables
are those of Session R's `ground_ordering_spec.rs` at `a4f59ab28`.

1. The 15 kinds, 8 comparisons each, 120 cases. For each case the function
   and the reducer give the same answer, and it is the answer in R's table.
2. R's 22 other cases: two scales, two kinds, signed zero, not a number.
3. Every comparator on every pair of the 15 kinds, 1,350 cases, through the
   function: what is defined, and one charge or none.
4. A charge that fails stops the comparison.
5. A value that is not one expression is not ordered and is compared for
   equality.

For 1 and 2 the charge is compared too: the charge the function makes is in
the reducer's list of charges for the same expression, and the reducer makes
a charge of that name one time more than for the two operands alone.

R's own `ground_ordering_spec.rs` was run on this branch from a copy that is
not committed: 2 passed.

## Checks

Debug build.

| Tests | Result |
| --- | --- |
| `rholang` library tests, feature on | 1,575 passed, 3 ignored |
| `comparison_spec`, feature on and off | 5 passed |
| R's `ground_ordering_spec`, copy | 2 passed |
| `reduce_spec` | 119 passed |
| `reduce_deep_spec` | 21 passed |
| `numeric_types_spec` | 42 passed |
| `rholang_numeric_eval_spec` | 25 passed |
| `interpreter_spec` | 7 passed |
| `cost_syntax_spec` | 4 passed |
| `seal_record_spec` | 20 passed |
| `guard_seal_spec` | 17 passed |
| `guard_replay_spec` | 16 passed |

Not run: the other `rholang` integration tests, any `casper` test, the node.

## Limits

- The reducer's total phlo for an expression was not compared with a build
  from before the change. The evidence that it is the same is the tests
  above, which pin costs, and that the same cost functions are called in the
  same order.
- The where-guard checker and the matcher were not read for a comparison of
  their own. This change does not touch them.
