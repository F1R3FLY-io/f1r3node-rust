# O-5 on the node: where-conditions at the compile step

Branch `f1r3lang-ca/O-5-node`, cut from `f1r3lang-ca/integration` at
`1d177f19`. The repository's `AGENTS.md` is followed: no code comments; the
explanation is here.

## What was built

1. **The parser pin** moves to rholang-rs `f1r3lang-ca/integration` at
   `580b4394`. It brings `Proc::Modality` and `BinaryExpOp::Implies`. Outside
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

## Not met: the exit test through the deploy entry point

A receive with a lowered where-condition never fires on this branch. The
commit site, `Matcher::check_commit`, decides a guard with `guard::decide`,
which uses `Expressions` alone. `Expressions` reads the where-guard tuple as
a value that is not a Boolean, and answers "does not hold". Session D's
`Guards`, which sends a where-guard to `Formulae`, is used only in tests
(O-5 decision 25: "The commit site is not changed"). The commit site is
Session C's, and it needs the store and the logic images. It is not changed
here.

Three tests state the exit test through the deploy entry point, in play and
in replay, and are ignored with this reason:
`a_receive_with_a_modal_condition_fires_exactly_when_the_condition_holds`,
`the_body_of_the_modality_decides`,
`a_value_the_receive_binds_is_taken_by_its_place_among_the_bound`.

What is tested instead: the same eight programs are compiled with the
theories of a runtime in which the theory is installed by a deploy; the
compiled pattern is matched against the compiled datum with the node's
matcher; and `Guards::decide` is given the receive's compiled condition and
the matched values. It holds exactly when the condition holds, in all eight.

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
