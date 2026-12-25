# F-2: a where-condition that uses a variable of an earlier bind

Branch `f1r3lang-ca/F-2-two-bind`, from `4a884af60`. Session R.

The Glossary anchors are not cited. The STE Check and the reference checker were not run.

## Ruling

Meredith, 23 Dec: the sequential two-bind where-condition is to work, with no compile refusal.
A where-condition on a later bind may use a variable that an earlier bind in sequence, or an enclosing receive, binds.
The variable may be the subject of the condition, or a hole in its template, or both.
The text "is not bound by the receive" stays as written and still applies to a variable that no receive binds.

## Before the change

On `4a884af60`, with 27 forms, each with data that makes the condition true and data that makes it false:

| Form | Result |
| --- | --- |
| One bind; `&` in all shapes; `;` or nesting with a condition about the bind that carries it | Fired when true, not when false |
| `;` or nesting, subject bound by the earlier receive | Run-time error `Illegal Substitution` |
| `;` or nesting, template uses a variable of the earlier receive | Compile refusal "is not bound by the receive" |
| A bare variable bound on a typed channel | Refused by sort rule 3; not changed |

## Mechanism

The sequence `;` becomes nested receives, so `;` and nesting by hand use one mechanism.

1. The compiler keeps the term variables of each enclosing receive while it normalizes the body of that receive.
   A variable applies only while its name still refers to the same binding.
2. The where-guard builder reads these variables together with the variables of the receive that carries the condition.
   A variable of the same receive takes priority over an earlier variable of the same name.
3. A guard that uses no earlier variable has the same bytes as before.
4. A guard that uses an earlier variable has a seventh part: the list of the earlier values.
   A slot that refers to an earlier value is a negative number: `-1` is the first earlier value.
   In the compiled program each earlier value is a bound variable.
5. Substitution replaces each bound variable with the stored term when the earlier receive fires.
   For a guard with earlier values, the reducer substitutes in the scope of the receive in both guard modes.
6. The resolver reads a slot from the arriving candidate or from the earlier values.

## Files

| File | Owner | Change |
| --- | --- | --- |
| `compiler/theory_check.rs` | R | The stack of enclosing term variables |
| `compiler/where_check.rs` | S | `where_guard` and `under_a_membrane` read the earlier variables |
| `compiler/normalizer/processes/p_input_normalizer.rs` | S | Collects the earlier variables; normalizes the body inside the stack |
| `f1r3lang_oslf.rs` | S | `ReachingGuard`, `Slot`, `recognise_reaching`, `reaching_back`; the resolver |
| `reduce.rs` | Q | One condition in `eval_receive` |

S and Q have not reviewed these edits.

## Charging

No charge was added or changed.

- The check is charged on the arrival of the later datum, as one guard charge on that event.
- With no membrane the deploy pays. Under a membrane the seal pays.
- The check costs what the same check costs on one bind or in a join.
- The stored condition is larger: 313 bytes without earlier values, 351 to 400 bytes compiled, 561 to 787 bytes after substitution, in the test theory.
- In the test harness the deploy phlo does not change with these bytes.
  A receive that reaches back and its twin cost 416, 14, 3, 15 and 14 phlo in five deploys.

## Measured, existing behaviour

A condition whose template has a named hole has a guard charge of 0 phlo.
This occurs in the `&` form on `4a884af60` and is not changed here.

## Which reading a `matches` gets in a guard

Ruling from Meredith, 25 Dec: the right-hand side decides, wherever the subject was bound.
A term template is a where-condition. Anything else is the ordinary rholang `matches`.
This replaces the ruling of 24 Dec on an ordinary pattern on an earlier variable.

The compiler reads the right-hand side as a where-condition when its top node is one of these:
a term template, a modality, `true`, `not`, `and`, `or`, `implies`.
Any other right-hand side is an ordinary pattern, and the guard compiles as an ordinary expression.

Whether `true`, `not`, `and`, `or` and `implies` stay on this list is not ruled. They stay as built.

Rulings from Meredith, 25 Dec, later the same day:

1. A malformed where-condition is refused in every position.
2. Rule 4 covers an ordinary `matches` on a variable bound to a term, as it covers `==` (TD-60).

The text "where-condition: not a condition" is not changed. It applies when both of these hold:

- The right-hand side has one of the top nodes above, and a term binds the subject: in the same receive, in another bind of the same join, in an earlier bind, or in an enclosing receive.
- A part of the right-hand side is not a condition: an operand of `not`, `and`, `or` or `implies`, the body of a modality, or the condition of a wildcard hole `${_ : cond}`.

Examples that give the text: `c matches (not (1 + 1))`, ``c matches (W:E`a` and 5)``, `c matches (true or [1])`.
For an earlier or enclosing subject this is a refusal that `4a884af60` did not give.

`where_check::is_a_condition(guard, bound_to_a_term)` is the one test for "is a condition".
The where-guard builder uses it. The sort checker is to use it, so that the two cannot disagree; that change is S's.
On this branch the sort checker still skips a guard whose subject is a term variable, so an ordinary `matches` on a term variable compiles.
With the sort checker narrowed, each such guard gives the rule 4 text; the test for this is in the exit test and is ignored until S's change.

A variable that a hole at a ground sort binds is a rho value. An ordinary `matches` on it compiles in every position.
The patterns `_`, `5`, `[..._]`, `"text"`, `x` and `[1, 2]` were run with seal records off and on.
`_` and `x` give the run-time error `Illegal Substitution` in the `;` and nested forms, and with seal records on in the other forms.
That error is in the ordinary substitution of a guard, which this branch does not change.

## Exit test

`rholang/tests/two_bind_forms_spec.rs`.
