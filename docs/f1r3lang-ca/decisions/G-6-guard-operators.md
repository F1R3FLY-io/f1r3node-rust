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

## One change for Int, as first built

In the first drop of this branch (`de8e71603`) a guard wrapped on `+` and
`-` as the reducer does. TD-55 replaces that: see "The second drop".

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

## The second drop

Session Q, 2026-12-24. Rulings of Meredith, 22 to 24 December. The branch
first takes `f1r3lang-ca/integration` at `575e9d9e9` by the merge
`ff4982329`; the suites were rerun on the merge and passed.

A guard computes as the reducer does, through the evaluator's meter, at
the reducer's charge, with three places where a guard is stricter than a
body.

### What the reducer has in a body

Read before building, as ordered. Nothing was missing.

- **`++` on two byte arrays:** the reducer has it.
- **Unary minus:** the reducer has it on Int, Int32, BigInt, BigRat,
  FixedPoint, Float64 and Float32. On the four unsigned kinds, and on
  every kind that is not a number, it gives an error.

### What was built

- **Unary minus is one function.** `operation::negate(value, charge)` is
  the reducer's arm, moved by a script. The reducer calls it. The
  evaluator asks the meter (`Meter::negated`) and the guard's meter
  answers with `negate`.
- **TD-55, integer overflow.** `operation::wraps(operator, left, right)`
  says whether `+` or `-` on a fixed-width kind leaves the range of the
  kind. The guard's meter runs the reducer's operation, so the charge is
  the reducer's, and then gives "not defined" if `wraps` is true. The
  other overflows are errors in the reducer already: `*`, the least Int
  divided by -1, and minus the least Int.
- **TD-56, not a number.** An ordering comparison runs as before, so the
  charge is the same, and then gives "not defined" if either side is a
  NaN. For `==` and `!=` the evaluator asks the meter
  (`Meter::refuses_not_a_number`) and gives an error if either side
  holds a NaN.
- **The body is not changed.** `+` and `-` wrap there, and a NaN compares
  by the IEEE rule there.

### What `==` and `!=` do with a NaN

Both give an error, so the whole guard does not hold. `a == b`,
`a != b`, `not (a == b)` and `not (a != b)` all fail to hold when a side
is a NaN. This is the only reading in which no guard holds on a NaN: with
the IEEE reading `a != b` holds, and with "both are false" `not (a == b)`
holds.

"Holds a NaN" is the reducer's own test, `par_contains_nan_double`. It
looks at the value and inside lists, tuples, sets and maps, for Float64
and Float32. So `[a] != [b]` and `{1: a} != {1: b}` do not hold either.

**One route is left, and it is the reducer's.** The test does not look
inside a quoted process. Two equal processes that hold a NaN in a send
are equal as terms, in a guard and in a body. No float is compared in
that case.

### The no-seals path

A guard on a continuation stored without `guard_collections`, which is
the reading a runtime uses when seals are not recorded, is left alone.
It is the same evaluator code, so both changes are behind the meter and
that reading's meter does not ask for them.

- **Ordering on a float is not provided there**, NaN or not, so no
  ordering guard holds and `not` does not change that.
- **`==` and `!=` keep the IEEE reading there:** `a != a` holds on a NaN.
- **Arithmetic is on Int only there**, with the old overflow refusal, and
  unary minus is on Int only.

### The guard of a `match` case

`CaseGuard` has the same rules: unary minus on every signed numeric
kind, an overflow stops it, a NaN in a comparison stops it. It charges
nothing, as today.

### Charges

No existing guard pin moved except the two rows that TD-55 rules.

- **Moved by TD-55.** In the first drop two rows pinned a guard that
  wrapped: `(a + b) < r` on the greatest Int and 1 held at 39, and
  `(a + b) == r` on `200u8` and `100u8` held at 51. Both now do not
  hold at 25: the two variables and the sum. The comparison is not
  reached.
- **Changed in verdict only, by TD-56.** The equality test of CA-32 had
  three NaN rows with the IEEE verdict. They are now in the NaN test.
- **A guard stopped by an overflow** is charged what was done: 25 for
  `+` and `-` (two variables and 3), 31 for `*` and for the least Int
  divided by -1 (two variables and 9), 11 for minus the least Int.
- **A comparison stopped by a NaN** is charged as the same comparison on
  numbers: 25 for an ordering, 58 for `==` or `!=` on Float64 and 46 on
  Float32.
- **Unary minus** charges what the reducer charges: nothing on Int,
  Int32 and the floats, and by length on BigInt, BigRat and FixedPoint.
  The whole guard `(-a) == r` is pinned for each kind.

### Tests

In `rholang/tests/guard_comparison_spec.rs` (36 tests):

- The example, lists and strings, true and false: as in the first drop,
  223 and 93.
- One row for each operator on each numeric kind, equal and not equal:
  `a_guard_does_arithmetic_on_every_numeric_kind_and_gives_what_the_reducer_gives`.
- `a_guard_negates_every_signed_numeric_kind_and_no_unsigned_kind`.
- `an_integer_overflow_stops_the_whole_guard_also_under_not_and_the_body_still_wraps`:
  20 rows over the six fixed-width kinds; each with `==`, `!=`, `not` of
  each, and `or true`. The same expression in a body wraps for `+` and
  `-` and is refused for the others.
- `a_comparison_with_not_a_number_stops_the_whole_guard_also_under_not`:
  Float64 and Float32, NaN on the left, on the right and on both sides;
  twelve comparisons; alone, under `not`, and with `or true` on each
  side.
- `not_a_number_made_inside_the_guard_stops_it_and_a_number_does_not`.
- The match-case test has rows for overflow, unary minus and NaN.

In `rholang/tests/guard_replay_commit_spec.rs` (5 tests), twelve guards
with operators, among them the example, an overflow under `not`, and a
NaN under `not`:

- A leader that commits anything records a COMM whose guard is false.
  Replay does not make the COMM and refuses the log with
  `UnusedCommEvent`.
- With a send that makes the guard true, an honest and a dishonest
  leader both replay to the same root. With a send that makes it false,
  an honest leader records no COMM.

In `rholang/tests/operation_spec.rs` (6 tests): `negate` against the
reducer for every kind, and `wraps` against 20 cases.

### What the evaluator still cannot perform, now

The first table above stands. The second is now:

| Written | In a guard |
| --- | --- |
| `set + element` | does not hold |
| `set - element`, `map - key` | does not hold |
| `set ++ set`, `map ++ map` | does not hold |

Unary minus is no longer in it.

## Checks

Run on this branch after the second drop, with the feature
`f1r3lang-ddl`:

- `guard_comparison_spec`: 36 passed.
- `guard_replay_commit_spec`: 5 passed.
- `operation_spec`: 6 passed.
- `rho-pure-eval`: 41 passed.
- The rholang library tests: 1,575 passed, 3 ignored.
- Guard, seal and replay: `guard_replay_spec` 16, `guard_seal_spec` 17,
  `guard_arrival_spec` 7, `expression_guard_fixed_point_spec` 3,
  `seal_record_spec` 20, `seal_wiring_spec` 9, `hash_seal_spec` 11,
  `storage_left_in_space_spec` 5, `delta_sigma_spec` 8.
- Where: `where_condition_spec` 8, `where_examples_compile` 5,
  `where_guard_spelled_leaf_spec` 1, `f1r3lang_where_binders` 5,
  `f1r3lang_where_e2e` 21.
- Reducer and numbers: `reduce_spec` 119, `comparison_spec` 5,
  `interpreter_spec` 7, `cost_syntax_spec` 4, `ground_ordering_spec` 2,
  `fixed_point_scale_spec` 3 (1 ignored), `numeric_types_spec` 42,
  `rholang_numeric_eval_spec` 25.
- The combined rholang test target `mod`, which holds the cost accounting
  spec: 439 passed, 1 ignored.
- `cargo check -p rholang` with the feature off builds.

Not run: the casper tests and the node.

## Seal records off and on (24 December)

Rulings from Meredith, 24 December: conditions are pure. A method call in
a guard is refused at compile. A guard that is false or unwise is not
refused.

This section cites no Glossary anchors. The STE Check and the reference
checker were not run.

### Merged

`f1r3lang-ca/G-7-guard-method-refusal` at `e9e86b8a7` is merged into this
branch. The two tests that pinned a method call in a guard as "does not
evaluate" now expect the compile refusal and its method name.

### The byte array constant

`"ab".hexToBytes()` in a guard is refused with the methods. The value is
bound outside the receive:

```
match "ab".hexToBytes() { k => for (@x <- ch where x == k) { P } }
```

`guard_replay_commit_spec` runs this with seal records on and off, for a
datum that holds and a datum that does not, on play and on replay, with
an honest leader and with a leader that commits anything.
`guard_comparison_spec` pins its charge with seal records on: 29.

### What is built

1. A receive guard that uses a value from outside its own binds is
   substituted in the scope of the receive with seal records off, as it
   is with seal records on. The test is the free variables of the guard:
   an index at or above the bind count of the receive. A guard that uses
   only its own binds is substituted as before, so its stored bytes do
   not change.
2. The guard of a match case uses the uncharged meter of the reducer with
   seal records off, as it does with seal records on.

Nothing on the path with seal records on is changed.

### What is not built, and why

With seal records off, a receive guard still has the old reading: no
ordering on Float64, Float32, BigInt; no arithmetic or unary minus beyond
Int; no `++`; no variable inside a collection; `!=` on NaN holds.

One mechanism closes all of these rows: store `guard_collections` for
every guarded receive, and charge only when the continuation has a seal.
A trial of that mechanism gave one verdict on all 57 rows of
`guard_records_agree_spec`. The trial also moved the state root that
`seal_record_spec::a_legacy_runtime_keeps_the_golden_root` pins, because
the flag is part of the stored continuation. The trial is not committed.
The decision is escalated.

`guard_records_agree_spec` pins the 14 receive rows that differ.

### Tests whose verdict with seal records off moved

| Test | Old | New |
| --- | --- | --- |
| `guard_seal_spec`, a captured variable, `r == lim`, values equal | does not fire | fires |
| `guard_seal_spec`, match case, `[a, b] == [1, 2]` | does not fire | fires |
| `guard_seal_spec`, receive, `[a, b] == [1, 2]` | does not fire | does not fire |

The two tests are renamed to state the new verdicts.

## Rulings of 25 December

This section cites no Glossary anchors. The STE Check and the reference
checker were not run.

### One reading on both paths

`guard_collections` is stored for every guarded receive, with seal
records on and off. A guard is charged only when its continuation carries
a seal, so with seal records off there is no payer and no charge. A guard
is always substituted in the scope of its receive. This is the one rule
on the line that `F-2-two-bind` also changed; `F-2-two-bind` at
`0d1ae1774` is merged.

The legacy golden root in `seal_record_spec` moved:

- Old: `fecfafeb700f16095867df4095ce1e4b431b6d9a218ff7d347fc8d7f25133f32`
- New: `9f71878e001fdb64a61ad2887574ab93e883dbb66775fdde5042d2db35892397`

The stored flag alone gives
`8ec0fdd7105a05a004bedf7a5c6bf1a3383cb69c1201cf898c14039375f88e1e`. The
substitution in the scope of the receive gives the new root above.

`guard_records_agree_spec` asserts one verdict on every row.

### The builtin operators

A guard computes these through the meter:

| Operator | Shared function in `operation.rs` | Charge in a guard |
| --- | --- | --- |
| set `+` element | `added_to_set` | 10 and 3 |
| set `-` element | `removed_from_set` | 10 and 3 |
| map `-` key | `removed_from_map` | 10 and 3 |
| set `++` set | `united_sets` | 3 for each element on the right |
| map `++` map | `united_maps` | 3 for each pair on the right |
| set `--` set | `set_without` | 10, and 3 for each element on the right |
| `%%` | `string_pair`, `interpolate` | 10, and string length times map size |
| `matches`, ordinary pattern | `matched` | 1 for each step of the matcher |

The reducer's add, delete, union and diff methods and its `%%` arm call
the same functions. The four method bodies were read line by line. They
read their operands and charge. They do not use the space, a random
state or a name.

An error in an operator stops the whole guard (TD-51). `matches` takes its
step budget from what is left of the guard budget.

### Charges of the body that a guard does not make

The body evaluates the operands of a collection operator again inside the
method, and evaluates the result again. Each of these costs 10 for each
element of the collection. The body substitutes the target and the
pattern of a `matches` and charges for their size. A guard does not do
this work and does not charge for it. This difference is escalated.

### `matches` and substitution

The substitution of a guard substitutes the pattern of a `matches` one
level deeper than its target, as the reducer does when it evaluates a
`matches`. This setting is used only for a receive guard. Before, a
wildcard or a free variable in the pattern gave "Illegal Substitution".

### Pins with seal records on that moved

Seven rows of `guard_comparison_spec` pinned that a guard cannot compute a
collection operator. They are replaced by `ON_COLLECTIONS`:

| Guard | Old | New |
| --- | --- | --- |
| `Set(1) ++ Set(2)` | does not hold, 52 | holds, 137 |
| `{1: 2} ++ {3: 4}` | does not hold, 72 | holds, 226 |
| `Set(1) + 2` | does not hold, 32 | holds, 127 |
| `Set(1, 2) - 2` | does not hold, 42 | holds, 109 |
| `{1: 2, 3: 4} - 3` | does not hold, 63 | holds, 164 |
| `Set(1, 2) -- Set(2)` | does not hold, 0 | holds, 129 |
| `"${x}" %% {"x": 1}` | does not hold, 0 | holds, 92 |

The same setting is used where the general substitution passes through
the condition of a nested receive and the guard of a match case.

### Other pins that moved

| Test | Old | New |
| --- | --- | --- |
| `guard_comparison_spec`, match case, `Set(1) ++ Set(2)` | not taken | taken |
| `two_bind_forms_spec`, earlier term variable, `c matches _` | "Illegal Substitution", does not fire | fires |
| `two_bind_forms_spec`, earlier term variable, `c matches [..._]` | does not fire | fires |
| `two_bind_forms_spec`, earlier term variable, `c matches 5` | does not fire | does not fire |

The row `c matches [..._]` fires on a variable that holds a term of a
theory. An ordinary pattern sees how the term is stored. This is
escalated with the compile half of `matches`.

### Play and replay phlo with seal records off

One round. With seal records off the runtime balances: the cost of play
equals the cost of replay plus the search work that replay computes from
the log (617 against 607 and 10 for a receive with no guard; 671 against
647 and 24 with a guard). The harness of `guard_comparison_spec` adds the
work that the COMM ledger books to the cost. With seal records off the
ledger books the search on play and not on replay, and the cost already
holds it, so the sum of the harness differs by the search work. The
harness is valid with seal records on only.
