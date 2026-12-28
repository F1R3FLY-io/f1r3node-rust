# O-5 on the node: where-conditions at the compile step

Branch `f1r3lang-ca/O-5-node`, cut from `f1r3lang-ca/integration` at
`1d177f19` and rebased onto `6e4cc8db`. The repository's `AGENTS.md` is followed: no code comments; the
explanation is here.

## What was built

1. **The parser pin** moves to rholang-rs `f1r3lang-ca/integration` at
   `360a2861` (the condition syntax as ruled final on 2026-12-19). It brings `Proc::Modality` and `BinaryExpOp::Implies`. Outside
   a where-condition the normalizer refuses both by name with a span.
2. **The compile step** (`compiler/where_check.rs`, feature `f1r3lang-ddl`).
   When a receive's guard is a where-condition, the normalizer does not
   normalize it as an expression. It reads it with `cond::where_condition`,
   converts the tree to Session D's surface types, calls `lower_where`, and
   puts the guard `Par` it returns in the receive's `condition`. Then it
   charges `parsing_cost` on the written bytes that `lower_where` returned.
3. **Errors.** An error from the condition parser or from `lower_where` is a
   deploy error, `InterpreterError::TheoryError`, with its span. It is billed
   as any theory error: what the compile step charged so far.
4. **The sort check** does not walk a receive's guard that is a
   where-condition. `lower_where` sorts the condition against the theory.

## Decisions (reversible)

1. **What makes a guard a where-condition.** The guard is `x matches ...`
   with `x` bound to a term by this receive, or it is a modality. A guard
   whose `and`, `or`, `implies` or `not` reach such a piece is the mixed
   case. Every other guard is an expression, as before; `c == T:S`a`` stays
   an expression.
2. **A mixed guard is refused by name**, "mixed guard", with the span of the
   whole guard. This includes `x matches a and b` without parentheses, so
   the message also says that a condition with connectives is written with
   parentheses.
3. **A repeated hole with a where-condition is refused by name**, with the
   span of the guard. The repeated hole's equalities are an expression and
   one receive has one condition.
4. **Spans.** `lower_where` takes byte offsets. The compile step keeps the
   source text for the time of the normalization (`theory_check::with_source`)
   and converts line and column to an offset at the call, and an error's
   offsets back. Columns count bytes.
5. **The subject's sort.** `lower_where` needs the sort of each variable the
   receive binds. The compile step knows it only for a variable bound by a
   pattern that is the hole alone, `@T:Sort`${x}``: the sort is the
   pattern's type. A where-condition whose subject is a hole inside a larger
   pattern is refused: "the sort of `x` is not known". A `${x}` value in a
   template that names such a variable is refused by `lower_where` as not
   bound. Giving every hole its sort needs the parse to report the category
   at each hole; not built.
6. **A hole that stands alone is parsed at the pattern's type.** Before, the
   hole had no category, and in the regex theory `@R:Pattern`${c}`` had three
   parses and was refused. This changes T-3d's parse for this one shape.
7. **The index of a bound variable** is its level in the receive's free map.
   The matcher hands the commit site the bound values in that order. Tested
   with two patterns in both orders.
8. **The theory of a condition** is the theory of its subject's pattern. The
   variables offered to `lower_where` are those of that theory with a known
   sort.
9. **`TheoryLookup::where_parts`** gives the stored theory's hash, its parser
   image and its logic image. `InstalledTheories` reads the theory by name
   and takes the logic image from one process-wide `LogicImages`, as it takes
   the parser from one `ParserImageCache`. The default answers that the
   lookup serves no where-conditions.
10. **The charge** goes through the context's `charge`, which takes text. It
    is given text of the same length as the written bytes; `parsing_cost`
    reads the length only.
11. **Order of the charge.** `lower_where` runs first and its bytes are
    charged after, as the tranche says. A lowering error is billed nothing
    for the condition.
12. **Other guards.** A where-condition in the guard of a `match` case or of
    a `select` branch is not lowered. A modality or `implies` there is
    refused by the normalizer.
13. **G-1.** This branch does not have the skeleton. When G-1 is rebased, the
    skeleton compile must put a placeholder where `where_guard` lowers. The
    gate does not read a receive's condition.

## The exit test through the deploy entry point

On the first cut (integration `1d177f19`) a receive with a lowered
where-condition never fired: the commit site decided guards with
`Expressions` alone. Session D wired `Guards` in at the commit site in
integration `6e4cc8db`. After the rebase the three tests that state the exit
test pass, in play and in replay, with the same cost, data and state root:
`a_receive_with_a_modal_condition_fires_exactly_when_the_condition_holds`,
`the_body_of_the_modality_decides`,
`a_value_the_receive_binds_is_taken_by_its_place_among_the_bound`.

`the_compiled_guard_holds_exactly_when_the_condition_holds` stays: it gives
`Guards::decide` the compiled condition and the values the node's matcher
binds, without the commit site.

## After the manager's message of 2026-12-19, 08:29

14. **The theory is named in every where-condition error.** Before the
    subject's theory is known, the error names the theory of the first
    subject the guard writes that the receive binds to a term, or else of
    the first term variable of the receive. If the receive binds no term,
    the error has no theory and prints without one.
15. **A where-condition's subject must be bound by a term pattern.** The
    condition is a formula of one theory's logic about one term. The
    theory is the theory of the pattern that binds the subject, and the
    sort the formula is checked at is the sort of the subject. A variable
    bound by a rho pattern has neither. So `x matches (cond)` with `x`
    bound by `@x` is not a where-condition: it is Rholang's `matches`, and
    the sort check refuses a term in it under its own rules.
16. **Holes with no sort: nothing more is built here.** Meredith is ruling
    on one rule for every hole (the most general sort the position
    allows), and Session D will build one function for both callers.
    Decision 6, a hole that stands alone takes the pattern's type, is that
    rule for that case and stands. Until the function exists decision 5
    holds: a subject inside a larger pattern is refused.

## Found: the conversion allowance refuses short terms of the regex theory

The ruled allowance is 34 work and 162 bytes for each byte of a term's body
plus one. In `RegexNullable` the conversion of the smallest terms measures:

| body | bytes | work used | bytes used | work allowed |
|---|---|---|---|---|
| `${c}` | 4 | 227 | 307 | 170 |
| `.` | 1 | 234 | 387 | 68 |
| `nNil` | 4 | 234 | 387 | 170 |
| `.*` | 2 | 266 | 550 | 102 |
| `.?` | 2 | 270 | 554 | 102 |
| `nAltLeft(.,nNil)` | 16 | 303 | 715 | 578 |

So `.`, `nNil` and a hole alone are refused: "the term has no stored form:
reflected codec work limit exhausted". There is a cost of about 200 work
that does not grow with the body. The constants are not changed here. The
tests pad short bodies with spaces, which the allowance counts.

## Found: a hole with no sort is ambiguous in the regex theory

`@R:NFrames`nAltLeft(${d},nNil)`` has five parses and is refused: a hole
where a `Pattern` stands also parses under `PLiteral` and the other unit
rules. T-3d gives a hole no category. Decision 6 covers only the hole alone.

17. **Superseded by `read_template`** (branch `f1r3lang-ca/holes`,
    `T-3d.md`): decisions 5 and 6, and the last sentence of 16. Every hole
    has a sort, and the hole alone is no longer treated apart.

## A where-condition under a membrane (branch `f1r3lang-ca/O-5-membrane`)

The normative form is `where {% cond %}[t1]`. It did not compile: the
compile step looked only at the guard itself, the sealed guard was
normalized as an expression, and the sort check refused the subject under
rule 4.

18. **The condition is lowered inside the membrane and the seal is kept.**
    When the guard is a signed term whose body holds a where-condition, the
    body is lowered as any where-condition is (`where_guard`), and the signed
    term is then normalized as it always was, with the lowered guard standing
    where the body was. The receive's condition is the sealed guard:
    one `CostSignedTerm` whose body is the where-guard tuple. The commit site
    already reads a sealed guard's payer from that form.
19. **How the body is replaced.** `where_check::with_lowered(condition,
    lowered, f)` holds the lowered guard for the time of `f`, keyed by the
    address of the condition's node in the parse. `normalize_ann_proc`
    answers with it when it reaches that node. The desugaring of a signed
    term copies the body's `AnnProc` but not the node it points to, so the
    key survives it. Nothing else is normalized differently.
20. **The sort check** checks the seal of such a guard as any seal (rules 4,
    5 and 8) and leaves the condition to its own check.
21. **The refusals stay.** A mixed guard, a repeated hole and an unknown
    theory are refused inside a membrane as outside one. A membrane that is
    itself one operand of a connective is not looked through; the sort check
    refuses it under rule 4 as before.
22. **The skeleton** (G-1) keeps the membrane and puts the placeholder
    inside it.
23. **A hash seal on a where-condition** is not treated apart. Rule 8
    refuses a seal that holds anything of a theory. The reducer compares a
    hash seal with a body only at a signed term that is run, not at a guard
    (read, not tested).

Tested in `f1r3lang_where_e2e`, in source, in play and replay, with Session
D's rig: the check is charged to `t1` (the phlo booked to the seal equals
the checker's cost; with no membrane it is 0); an underfunded `t1` starves
the receive at the cost the checker reports, and the receive fires when
`t1` is funded again. Session D's
`a_membrane_on_the_condition_is_not_compiled_yet` is replaced by
`a_condition_under_a_membrane_is_charged_to_its_seal_and_not_to_the_deployer`.

24. **A hash seal on a where-condition is refused under rule 8** (replaces
    decision 23). Rule 8 refuses anything of a theory inside a process
    sealed by a hash, and a where-condition is of a theory: its subject is a
    theory-typed variable. The sort check applies the rule to the condition
    when the membrane's seal holds a hash, alone or in a compound. The error
    is at the subject, or at the first term or typed name the condition
    writes. An expression guard under a hash seal is as before.
25. **A membrane that is one operand of a connective is not looked
    through** (decision 21, restated at the manager's request).
    `{% c matches (cond) %}[t] and e` is not a where-condition: the compile
    step looks through a membrane only when it is the whole guard. The
    guard is checked as an expression and the sort check refuses the subject
    under rule 4.
26. **R-11: a where-condition on a sort that may hold a binder is refused
    at compile time** (Session D, ruled 2026-12-20). `lower_where` refuses
    when a binder production is reachable in the theory's grammar from the
    sort of the subject, or from the sort of a bound variable the condition
    mentions: "terms of Term may hold a binder (Lam); a where-condition on
    them cannot be decided yet". The production named is the first, in the
    grammar's order, that binds among those reachable. The refusal comes
    before the condition is lowered, so it also comes before a sort error
    in the same condition. It is a deploy error, charged as any failed
    compile. Why: a stored term that holds a binder leaf cannot be read
    back into the checker's `Term`, and the commit site then answered "does
    not hold" at no cost and in silence. The rule is conservative: it also
    refuses conditions on terms of such a sort that hold no binder.
    **It retires when the checker's `Term` gains binder and bound-variable
    forms.** `binder_within` is the one function to remove then.
