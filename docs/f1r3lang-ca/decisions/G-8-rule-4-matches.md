# G-8-rule-4-matches

Branch `f1r3lang-ca/G-8-rule-4-matches`, cut from
`f1r3lang-ca/G-7-guard-method-refusal` at `a28bab28`, with
`f1r3lang-ca/F-2-two-bind` at `ffe7d4034` merged into it.

## The merge

The two branches met in `p_input_normalizer.rs` and `f1r3lang_oslf.rs`. Git
merged both files without a conflict and nothing was edited by hand. In
`p_input_normalizer.rs` the G-7 guard check and R's reaching-guard edits sit
side by side; in `f1r3lang_oslf.rs` the CA-35 `TemplateEngine` wraps the
`NodeEngine` that R's earlier-bind slots use. R's side is taken as it is.

## The narrowing

`Checker::holds_a_condition` in `sort_check.rs` decided whether the sort
check leaves a receive guard to the where-condition check. It answered yes
for any `matches` whose left side is a variable bound to a term, whatever
stood on the right. It now calls `where_check::is_a_condition`, R's shared
test, and tells it which names are bound to a term (`Sort::Term`). That test
answers yes only when the right side is of the where surface: a term, a
modality, `true`, or `not`, `and`, `or`, `implies`. Any other guard goes to
the ordinary sort check, where a term variable used as the subject of an
ordinary `matches` is refused by rule 4 with the text the rule already had.
No text was added or changed.

Decisions taken, all reversible:

1. `where_check` is compiled only with the feature `f1r3lang-ddl`. Without
   the feature `holds_a_condition` keeps the body it had, so nothing a
   build without the feature says is changed. The other choice, answering
   no without the feature, would have moved which refusal a typed program
   meets first in such a build, and a refusal text is not mine to move.
2. The test `a_matches_with_an_ordinary_pattern_on_a_term_variable_is_refused_by_rule_4`
   in `two_bind_forms_spec.rs` loses its `#[ignore]` in the same commit and
   is otherwise untouched. It covers six ordinary patterns in five
   positions, 30 rows.

## What the rule does now, reported and not decided

Probed through the runtime with theory `W` extended by
`Box . xs:List(E)`, `Q . p:F1r3langProc`, `X . x:F1r3langTerm`; the probe
file is not committed.

| the subject `v` is bound by | `v matches _`, `x`, `5`, `[..._]` | `v matches (W:E`a`)` | `v matches (W:E`${_}`)` |
|---|---|---|---|
| a whole term `${v}`, or a hole at a theory type `w(${v})` | rule 4 on `v` | a condition; fires | a condition; fires |
| an element of a collection hole `box([${v}])`, `box([${v},${w}])` | rule 4 on `v` | a condition; compiles | a condition; compiles |
| a scalar hole `n(${v})`, sort not written | compiles | Theory error R-SYN-2, `(A ...)` has sort E and is used at sort Int | compiles |
| a scalar hole `n(${v:Int})`, sort written | compiles | rule 4 on the term on the right | rule 4 on the term on the right |
| a process hole `q(${v})`, sort not written | compiles | Theory error R-SYN-2, used at sort F1r3langProc | compiles |
| a process hole `q(${v:F1r3langProc})` | compiles | rule 4 on the term on the right | rule 4 on the term on the right |
| an element hole `x(${v})`, sort not written | compiles | Theory error R-SYN-2, used at sort F1r3langTerm | compiles |
| an element hole `x(${v:F1r3langTerm})` | compiles | rule 4 on the term on the right | rule 4 on the term on the right |

So `c matches _` and `c matches x` on a term variable are refused by rule 4
like every other ordinary pattern: the wildcard and the fresh variable are
not of the where surface. A variable bound to one element of a collection
hole is a term variable and is treated as one. A whole collection cannot be
bound to one variable in a pattern today: `box(${v})` does not parse as a
`W:E`, and `box(${v:List})` is refused because W has no type named List.

Three things seen on the way, none decided here:

- A hole at a ground sort whose sort is not written (`n(${v})`,
  `q(${v})`, `x(${v})`) reaches the sort check as a term variable, so
  `v matches (W:E`...`)` on it is passed to the where-condition check,
  which answers with R-SYN-2 for a closed template and accepts
  `(W:E`${_}`)`. The same hole with its sort written is refused by rule 4
  on the right-hand term. The two spellings of one hole meet different
  refusals.
- An ordinary `matches` in a guard compiles and never holds, on a typed and
  on an untyped channel alike: `for (@x <- c where x matches 5)` against
  `c!(5)` does not fire, while `where x == 5` does. This is the evaluation
  Q's G-6-guard-operators builds; it is not in this branch.
- A process or element datum could not be sent in the probe ("filling a
  hole at this ground sort from a rho value is not built yet"), so those
  rows are compile results only.
