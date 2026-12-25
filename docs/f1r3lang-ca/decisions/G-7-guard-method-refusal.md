# G-7-guard-method-refusal: a method call in a guard is refused at compile

Session S, 2026-12-24. Branch `f1r3lang-ca/G-7-guard-method-refusal`, from
integration at `575e9d9e9`. This file cites no Glossary anchors. The STE
Check and the reference checker were not run.

## The ruling

Meredith, 22 December: a guard that holds an operation the guard's
evaluator cannot perform is refused at compile, by name. Until now such a
guard compiled and never held (TD-52). The manager, 24 December: build the
refusal of a method call, with the two accepted texts, and add no other
text.

## What is built

`compiler/guard_check.rs`. `holds_no_method` walks the guard as it is
written and refuses it if a method call is anywhere in it. The first one in
the order written is named.

- **The guard of a receive** (`for`, with `<-`, `<=` or `<<-`, one bind or
  several, joined by `&` or `;`):
  "a guard cannot evaluate the method `length`; test it in the body, or
  match the shape in the receive pattern".
- **The guard of a match case:**
  "a guard cannot evaluate the method `length`; test it in the case's body,
  or match the shape in the case's pattern".
- The error is `InterpreterError::NormalizerError`, as for cost syntax in a
  pattern (`pattern_guard.rs`), so a deploy shows
  "Normalizer error: a guard cannot evaluate the method ...". No new error
  variant was added.
- **Every method name is refused**, a name the reducer does not have too:
  the guard's evaluator has no method at all.
- **Where it is called.** In `p_input_normalizer`, in the closure that
  normalizes a written guard, and in `p_match_normalizer` before the case's
  guard is normalized. Plain rholang and typed receives go through the
  same closure. With or without the `f1r3lang-ddl` feature.
- **A where-condition is not a guard here.** On a typed receive
  `c matches (T:S`...`)` is lowered by `where_guard` and the written guard
  is not normalized, so the check does not see it. A where-condition under
  a membrane is normalized with its lowered form in place; its template is
  text, not a tree, and holds no method.
- **Not refused:** arithmetic, `++`, unary minus, comparisons, `and`, `or`,
  `not`, and a method in the body, in a pattern or in a send.

## A lambda, an application and a Pi type (TD-59)

Meredith, 24 December: these three are refused in a guard for now. The
debt is a static check that the computation is pure and leaks no effect.

- The texts, the same for a receive and for a case:
  "In f1r3lang 1.4, a guard cannot evaluate a lambda; test it in the body",
  "... an application; ...", "... a Pi type; ...".
- **"f1r3lang 1.4" is one constant,**
  `rholang::rust::interpreter::language::NAME_AND_VERSION`. No text in the
  code holds it; `not_yet_refusal` puts it in. The tests build what they
  expect from the constant, so none of them holds it either. Only this
  record writes it out.
- The two method texts do not have the indicator, as ruled.
- **One walk.** `holds_what_a_guard_evaluates` (it was `holds_no_method`)
  walks the guard once, in the parser's pre-order, and refuses at the first
  of the four forms it meets. A guard with two of them is refused for the
  one written first; `((y) => y)(1)` is an application, since the
  application is the outer node.
- Same reach as the method refusal: the guard of a receive and of a match
  case, plain and typed receives, every form of receive. The
  where-condition is untouched.

## Where the five forms are recognized

All in the parser's tree (`rholang-parser`, `ast.rs`), by the node, before
the guard is normalized:

| Form | Node | Smallest guard | Now |
| --- | --- | --- | --- |
| lambda | `Proc::Lambda { params, body }` | `where (y) => y` | refused |
| application | `Proc::App { fun, args }` | `where x(1)` | refused |
| Pi type | `Proc::Pi { params, codomain }` | `where Int -> Bool` | refused |
| path map | `Proc::Collection(Collection::PathMap { elements, remainder })` | `where {| 1 |} == x` | refused (25 December) |
| zipper | none | `where x.readZipper() == y` | refused, as the method |

A zipper has no syntax of its own. A program gets one only from a method
of a path map (`readZipper`, `writeZipper`, `readZipperAt`,
`writeZipperAt`), so a guard cannot write one without a method call, and
that is refused by name. A zipper that arrives in a datum and is only
compared (`where x == y`) has nothing in the guard's text to refuse.

## A path map (25 December)

Meredith, 25 December: a path map written in a guard is refused, with no
version indicator, since it is left out by design:
"a guard cannot hold a path map; test it in the body". The same text for
a receive and for a case, and the same reach as the other refusals. It is
the same walk: a path map literal anywhere in the guard is the node
`Collection::PathMap`. A path map that arrives in a datum and is only
compared (`where x == y`) is not in the guard's text and is not refused;
nor is one in a pattern, in the body or in a send. Nothing is built for
zippers.

## Every text a guard can now be refused with by this check

1. "a guard cannot evaluate the method `NAME`; test it in the body, or
   match the shape in the receive pattern" (a receive)
2. "a guard cannot evaluate the method `NAME`; test it in the case's body,
   or match the shape in the case's pattern" (a match case)
3. "In LANGUAGE, a guard cannot evaluate a lambda; test it in the body"
4. "In LANGUAGE, a guard cannot evaluate an application; test it in the
   body"
5. "In LANGUAGE, a guard cannot evaluate a Pi type; test it in the body"
6. "a guard cannot hold a path map; test it in the body"

NAME is the method as written. LANGUAGE is the constant
`language::NAME_AND_VERSION`. Each text is shown after
"Normalizer error: ". Texts 3 to 6 are the same for a receive and a case.
The guard of a typed receive has, besides these, the two texts of the kind
check on a comparison (TD-47 and TD-49, in `where_check.rs`), which were
there before this branch.

## What is not built, and why

Ruled 25 December: no text for the rholang `matches` expression, `%%`,
`--` or the set and map operators. A guard is to compute them, which is
Q's work.

## To escalate

`"ab".hexToBytes()` is how rholang writes a byte array. A guard that
compares with one, `x == "ab".hexToBytes()`, is now refused, so a guard
cannot compare a byte array with a constant, only with another variable.
P's acceptance test `cmp_bytearray` writes this guard. Before this branch
it compiled and did not hold (the test failed at "holds"); now it is
refused at compile (the test fails at "play errors"). Whether
`hexToBytes` of a string literal in a guard is a constant the compiler
folds, or stays refused, is not decided here.

## Pinned

`rholang/tests/guard_method_refusal_spec.rs`:

- the two texts, letter for letter;
- each of the 55 methods of the reducer's table refused by name in the
  guard of an untyped receive, of a match case, and (with the feature) of
  a typed receive, there both on a variable the pattern binds and inside an
  arithmetic comparison;
- a method deeper in the guard, and the first written named;
- each form of receive;
- 13 guards without a method still compile, on a receive and on a case;
  on a typed receive three guards without a method and a where-condition
  still compile;
- a method in the body or in a send compiles.

## Run at `37b2214e`

- The whole rholang suite with `f1r3lang-ddl`: 3,122 pass, 1 fail, 72
  ignored. The one failure is Q's
  `td_52_today_a_method_call_in_a_guard_does_not_evaluate` in
  `guard_comparison_spec.rs`. It pins what this branch retires: the guard
  `"ab".hexToBytes() == "ab".hexToBytes()` compiling and not holding. It
  is Q's test and is not changed here.
- Every `.rho` and `.rhox` file of the repository (211) compiled before
  and after, not committed: none is refused by this rule.
- P's acceptance suite (`f1r3lang_ground_acceptance.rs` of `opt-T` at
  `496e59e6`, with its ignored tests, not committed): 98 pass and 8 fail;
  without the rule 97 pass and 9 fail. The eight are among the nine.
  `guard_method_call_on_collection_refused` now passes. `cmp_bytearray`
  fails both ways, for the reason under "To escalate".
- A search of every tracked `.rs`, `.rho` and `.rhox` file for a `where`
  followed by a method call found no rholang guard with one, other than
  the two above and this branch's tests.
- The build without the feature is clean; the 7 tests of the new file
  that need no theory pass without it.

## Run with the three forms (second commit)

- `guard_method_refusal_spec`: 15 tests with the feature, 12 without.
  Twelve guards with a lambda, an application or a Pi type, at the top of
  the guard and inside it, refused with the text built from the constant
  on an untyped receive, a match case and a typed receive; each form of
  receive; the first form written named; the three forms in a body or a
  send compile.
- Every `.rho` and `.rhox` file of the repository (211): none refused by
  these rules.
- P's acceptance suite as above: the same 98 pass and the same 8 fail.
- The whole rholang suite with `f1r3lang-ddl` at `f242e15d`: 3,128 pass,
  1 fail, 72 ignored. The failure is the same test of Q's as before.

## Run with the path map (third commit, `30aac75c`)

- `guard_method_refusal_spec`: 19 tests with the feature, 15 without.
  Five guards with a path map refused on an untyped receive, a match case,
  each form of receive and a typed receive; a path map that arrives and is
  compared, in a pattern, in the body or in a send compiles; of a path map
  and a method the first written is named.
- Every `.rho` and `.rhox` file of the repository (211): none refused.
- P's acceptance suite as above: the same 98 pass and the same 8 fail.
- The whole rholang suite with `f1r3lang-ddl`, run on `30aac75c` with the
  code of CA-35 (the next commit) in the tree: 3,130 pass, 3 fail, 72
  ignored. Two of the three were the pins CA-35 moves, since corrected in
  that commit; the third is the test of Q's.
