# CA-35: a closed template of a where-condition is charged as an equality

Session S, 2026-12-25. One commit on `f1r3lang-ca/G-7-guard-method-refusal`
(from integration at `575e9d9e9`), apart from the guard refusals. This file
cites no Glossary anchors. The STE Check and the reference checker were
not run.

## What was found

R, CA-35: a where-condition whose template has a named hole,
`d matches (W:E`w(${c})`)`, recorded a guard charge of 0 phlo. The check
was made and not charged. The where-check charges match steps. A named
hole is filled with the captured value before the match, so the template
is closed, and the matcher compares a closed pattern for equality before
it spends a step. A template with no hole was free the same way. A
wildcard hole leaves a variable, the matcher walks it, and steps are
charged.

## The ruling

Meredith, 25 December: a closed-template where-condition is charged at the
reducer's `==` charge.

## What is built

- The reducer's `==` charge is `equality_check_cost(left, right)`: the
  smaller of the two values' encoded lengths, in phlo. `comparison.rs`
  makes it for `==` and `!=`.
- `NodeEngine::matching` (`f1r3lang_oslf.rs`): when the pattern is a
  template of the condition and is closed once the captures are in, the
  steps it answers are that charge, for the subject and the filled
  template as the matcher has them. A match step is one phlo, so the
  checker charges the same number, inside its budget, as it charges steps.
- **When the budget does not cover it** the engine answers that the limit
  is reached, with the limit as the steps, before it compares. The
  condition is undecided for budget and the charge is what was left, as
  for a match that runs out of steps.
- **Only the condition's own templates.** The checker calls the same
  engine for the left side of a rewrite rule against each redex and for a
  context schema. Those were not ruled on and are not changed: a closed
  rule side still matches at no charge. `TemplateEngine` wraps the node's
  engine for one check and knows the condition's templates by their place
  in the sorted condition; the checker hands the engine those same
  references. `NodeEngine` keeps its two fields and its behaviour for
  anyone who calls it directly.
- A template under a modality is a template: it is compared with each
  reduct and charged each time.
- A template that keeps a variable or a wildcard is charged its steps, as
  before. Closed parts inside such a template are still compared at no
  step; not ruled on, not changed.

## Pins that moved

All in `rholang/tests/f1r3lang_oslf.rs`:

| Test | Guard | Old phlo | New phlo |
| --- | --- | --- | --- |
| `a_guard_that_cannot_be_checked_does_not_hold_at_no_cost_and_names_its_cause` | `(ForkYes)` on `forkYes`, holds | 0 | 226 |
| `verdict_and_cost_for_each_tier` | diamond over `(NReturn (BTrue) K)`, `K` captured, holds | 1,144 | 2,280 |
| `verdict_and_cost_for_each_tier` | `tau (DoneBool (BFalse)) or (TwinYes)`, does not hold | 1,200 | 2,335 |

Each new figure is the old one plus the smaller encoded length for each
closed template compared (one, one and three comparisons). The tests now
work the figure out from the lengths.

No other pin in the rholang suite moved, and none in P's acceptance suite.
`f1r3lang_where_e2e` and `where_condition_spec` use templates with a
wildcard or none that is closed.

## Pinned

`a_closed_template_is_charged_as_the_reducer_charges_an_equality` in
`rholang/tests/f1r3lang_oslf.rs`: a wildcard hole charged its steps as
before; a named hole with the captured value equal, different, and against
a subject of another shape; a template with no hole, holding and not; a
budget one phlo short gives undecided and charges the budget.

## Ruled, TD-62

Meredith, 25 December: a closed rule side, a context schema and the closed
parts of an open template stay free for now. They are a debt for the
cost-accounting phase, with the work cap of the behavioural check. Nothing
is built for them here.
