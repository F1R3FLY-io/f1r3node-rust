# Note for Session Q: the checker's verdict under a budget

Question: for a where-condition, is the checker's verdict under a budget
equal to its verdict with an unlimited budget whenever the budgeted run
decides? What of `Undecided` with cause `Budget`?

Answer, from `mettail-oslf-image` `check.rs` at `48b1f0d`: yes. Let C be
the cost of the run with an unlimited budget.

- Budget at or above C: the run is the unlimited run, step for step. Same
  verdict, same cause if undecided, same cost C.
- Budget below C: the verdict is `Undecided(Budget)`. Never `Holds`, never
  `DoesNotHold`, never another cause. The cost reported is what was charged
  before the stop, at most the budget.

So a budgeted run that returns anything but `Undecided(Budget)` did not meet
the budget, and agrees with the unlimited run in verdict and cost.
`Undecided(Budget)` says nothing: the unlimited verdict may be any of the
three, with any cause.

## Why (read)

1. `Run::exhausted` is set only where a charge would pass the budget
   (`charge`), where a match is cut short (`matched`, `LimitReached`), or
   where no match step is affordable (`Construct`).
2. Once it is set, `check` returns `Undecided(Budget)` for every condition
   it is then given (first line of `check`), `charge` charges nothing, and
   `tau` and `context` return `Undecided(Budget)` from their loops.
3. Every connective that has seen one undecided side evaluates the other
   side, which by 2 is `Undecided(Budget)`; `Cause::with` and `joined` keep
   `Budget` over any other cause. A decided verdict therefore needs every
   part it used to have been evaluated before the stop, and no part after
   it. By induction on the condition, the top verdict of a run that set
   `exhausted` is `Undecided(Budget)`.
4. A run that never set `exhausted` made the same charges in the same order
   as the unlimited run, so it is that run. Its cost is C, so the budget was
   at least C.

The price of this rule: the budgeted checker does not short-circuit past a
stop. `a and b` with `a` too dear and `b` false is `DoesNotHold` unlimited
and `Undecided(Budget)` under a budget below C, though `b` alone is cheap.

## What it rests on

- The price of match steps is monotone (`step_limit` takes it so).
- The engine gives the same outcome and step count under any limit it does
  not reach. For the node's engine this is the spatial matcher's
  `StepBudget`; not read here, but covered by the run below.
- Unlimited on the node is `i64::MAX` (`guard::unlimited`). A cost that
  overflows it would stop the run; not reachable in practice.

One mislabel: `NodeSchedule::substitution` prices a reduct it cannot reflect
at `u64::MAX`. The charge then fails and the verdict is `Undecided(Budget)`
though no budget would decide it. The statements above still hold, with C
infinite for that condition.

## At the commit site

`Formulae::decide` (`f1r3lang_oslf.rs`) maps `Undecided(Budget)` to
`Undecided`, and every other undecided cause to `DoesNotHold`. So there:
`Holds` and `DoesNotHold` under a budget equal the unlimited decision, and
`Undecided` appears exactly when the budget is below C.

## Run

`rholang/tests/opt_s_checker_counts.rs`,
`a_budget_below_the_cost_is_undecided_and_at_the_cost_decides_alike`: 16
conditions on RegexNullable (conjunction, disjunction, negation and `<||>`
up to 8 deep), 8,330 budgets. Every budget below C gave
`Undecided(Budget)` with cost at most the budget; C, C + 1 and 2C gave the
unlimited verdict and cost C. One theory; `<|K|>` and `implies` are not in
the sweep and rest on the reading.
