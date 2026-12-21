# G-4: the element ground check and the scalar kind test as reducer primitives

Session Q, 21 December 2026, on `f1r3lang-ca/G-4-element-check`, cut from
`f1r3lang-ca/G-1-ground-leaves` at `7e012660d`. It builds the primitive that
`design/element-ground-check.md` specifies. Nothing calls it yet: the
template that the theory check writes is Session R's.

This file cites no Glossary anchors. The STE Check and the reference
checker were not run.

## What is built

- `rholang/src/rust/interpreter/element_ground.rs`: the walk, `check`, and
  its unit tests. It is compiled with the feature `f1r3lang-ddl`, as the
  other f1r3lang modules are.
- `rholang/src/rust/interpreter/reduce.rs`: one entry in the method table
  and the method, behind the same feature.
- `rholang/tests/element_ground_check_spec.rs`: the specification's seven
  tests through the reducer, each in play and in replay.

The method takes one value and no argument. It returns the value it was
given, the same `Par`, or it fails the deploy with a reduce error whose
text is the specification's: "a term in a collection is not ground: a term
taken from under a binder cannot be an element".

It reads nothing but its value. It does not read or write the store, does
not hash, sort or copy, and does not use the native stack for depth: the
open collections are kept in a list on the heap.

## Decisions made here

Each can be changed without changing the others.

1. **The name is `^elementGround`.** A user program cannot collide with it
   for two reasons. The method table is closed: a deploy cannot define a
   method, only call one. And a deploy is source text, and the name is not
   one the source can spell: a method name is the parser's `var` token,
   which starts with a letter or an underscore
   (`rholang-tree-sitter/grammar.js` at the pinned `360a286`), and the test
   `the_name_is_not_one_a_source_program_can_write` gives the parser a call
   by this name and sees it refused. The `^` is the mark mettail already
   uses for labels that are not a user's (`^gnd`, `^nog`). For the second
   parser see "The second parser" below. The primitive does not rely on
   being unreachable: it is safe for any deploy to call.
2. **The schedule entry is one match step**, `match_steps_cost(1)`, which
   is 1 phlo. The schedule has no entry named a simple-pattern match. Its
   comment says a match step is a pattern level or an element a split
   reads, which is what one visit is. `match_eval_cost` (12) is the price
   of evaluating a `match` process and was not taken.
3. **The call itself is also charged, as every method call is.** The
   reducer charges `method_call_cost`, 10 phlo, before any method runs.
   **Ruled (TD-44):** the primitive stays on the common method path. One
   use costs 10 phlo for the call and 1 for each value visited below the
   top.
4. **A path map is walked as its stored list.** The stored form,
   `EPathMap`, is one list of values. It has no separate path and value.
   Each stored value is visited in stored order, and one that is a
   collection is walked. The manager confirmed this reading on
   2026-12-21.
5. **A map entry is its key and then its value**, in stored order, as
   specified.
6. **A list with a remainder or the connective flag is not treated
   apart.** Such a list is a pattern and is not a value a hole holds at
   run time.
7. **A list headed by a term tag with a reserved label is passed whole.**
   Session R's point, taken on 2026-12-21. When the head is a bare name
   that reads as a term tag and its label is not one mettail marks
   (`is_marked_object_label` is false: `^gnd`, `^nog`, a `^dynamic-` leaf
   and the other `^` labels), the list is the term's own structure. It is
   not walked and it cannot fail. Before, it was walked as a collection.
   It changes counts only: such a list at the top now costs no visit, and
   as an element it costs one.
   **One thing for Session R to confirm.** mettail marks the lambda, the
   multi-lambda, the bound-variable and the free-variable labels
   (`is_marked_object_label` is true for them). So a list headed by one of
   those is case 1 of the specification: it must carry its theory's `^gnd`
   or the check fails. R's note gives "a binder leaf, a bound-variable
   leaf" as examples of a reserved label that is passed whole; by
   mettail's function they are not, and the build follows the function.
   The unit test
   `a_list_headed_by_a_term_tag_with_a_reserved_label_is_passed_whole`
   pins both sides: a `^dynamic-` head passes whole, and a bound-variable
   head marked `^nog` fails.

## What was run

With `f1r3lang-ddl`, in the session workspace, debug build:

- `cargo test -p rholang --features f1r3lang-ddl --lib element_ground`:
  10 passed.
- `cargo test -p rholang --features f1r3lang-ddl --test
  element_ground_check_spec`: 10 passed.
- `seal_record_spec` 20, `guard_seal_spec` 17, `guard_replay_spec` 16: all
  passed, with the feature on and with it off.
- `cargo check -p rholang` with the feature off: builds.
- One check that the tests can fail: with the marker comparison replaced
  by "any second element", five of the ten reducer tests failed. The
  change was reverted.

Not run: the rest of the `rholang` tests, any `casper` test, and the node.

## The specification's tests, and where each is

| Specification | Reducer test (`element_ground_check_spec.rs`) | Unit test (`element_ground.rs`) |
| --- | --- | --- |
| 1. Every kind of collection passes, value unchanged | `every_kind_of_collection_passes_and_the_value_is_unchanged` | `every_kind_of_collection_with_ground_terms_scalars_and_processes_passes` |
| 2. `^nog` at depth 1 and 3, each kind, key and value | `a_term_that_is_not_ground_is_refused_with_the_text` | `a_term_that_is_not_ground_fails_at_depth_one_and_three_in_each_kind` |
| 3. The value itself a term | `the_value_itself_can_be_a_term` | `the_top_value_as_a_term_is_tested_and_not_charged` |
| 4. The charge | `one_match_step_is_charged_for_each_value_below_the_top`, `nine_visits_are_nine_match_steps_and_one_method_call`, `out_of_phlo_stops_the_walk_at_that_visit` | `one_visit_is_charged_for_each_value_below_the_top`, `the_walk_stops_at_the_first_failure_and_charges_up_to_it`, `the_charge_is_taken_before_the_value_is_looked_at` |
| 5. Another theory's tag and marker | `the_marker_must_be_of_the_terms_own_theory` | `a_term_must_carry_the_ground_marker_of_its_own_theory` |
| 6. A list that starts with a name that is not a tag | `a_list_that_starts_with_a_name_that_is_not_a_tag_is_walked` | `a_list_that_starts_with_a_name_that_is_not_a_tag_is_a_collection` |
| 7. Play and replay agree | every reducer test: each run is played, then replayed from play's log, and the error, the phlo spent, the visits and the list of charges are compared | |

How the reducer tests reach the method: the name cannot be written in
source, so each test builds the term, a send whose datum is the method
call, and gives it to the reducer's `inj`. That is the path a deploy takes
after it is parsed and normalized. The value out is compared, byte for
byte, with the same value sent with no call.

Limits of the tests:

- In the reducer tests the count of visits is the count of "match steps"
  entries in the cost log; nothing else in these terms makes that charge.
- A set's and a map's stored order is the order the reducer gives them
  when it evaluates the value, so in the reducer tests the count where a
  set or a map fails is checked only where it does not depend on that
  order. The unit tests fix the order and check the counts.
- The terms are made by hand with mettail's tag functions, for the
  theories `thA` and `thB`. No theory is installed.

## The collection kind test: `^collectionOfKind`

Added 2026-12-21. A hole at a collection sort that is filled from a rho
value must fail the deploy when the value is not that kind of collection.

- **Name:** `^collectionOfKind`, in `collection_kind.rs`. It is a sibling of
  `^scalarOfKind` and not the same method, so each keeps one fixed list of
  names and one error text. A source program cannot write it, by the same
  argument: a method name starts with a letter or `_`.
- **Form:** `value.^collectionOfKind(kind)`. The one argument is a string:
  `"List"`, `"Tuple"`, `"Set"`, `"Map"`, `"PathMap"` or `"Zipper"`
  (`COLLECTION_KINDS`).
- **Result:** the value, byte for byte, or the deploy fails.
- **Charge:** the 10 phlo of a method call, then one match step. The match
  step is taken before the value is looked at. No new schedule entry.
- **Error:** "a hole of the collection kind K was given W". W is the text
  `scalar_kind::found` gives: "a set", "a value of the kind Int", "an
  unforgeable name", "a process", "the empty process".
- **It does not look at elements.** It reads which collection the one
  expression is and nothing else. A list of 51 elements costs the same 11.
  `^elementGround` looks at elements.
- **One expression and nothing else.** A collection beside an unforgeable
  name, or two expressions, is "a process" and is refused. This is the
  reading ruled correct for the scalar test.
- **The argument.** No argument, two arguments: the usual argument-count
  error, and no match step is charged. An argument that is not one of the
  six names: "`^collectionOfKind`: the argument is not the name of a
  collection kind", after the match step.

### A stored term is not a `List`

Ruled 2026-12-21. A term in its stored form is a list: its tag, its marker,
its children. The `List` test reads the head of the list. When the head is
a bare name that reads as a term tag of a theory T, the value is refused:
"a hole of the collection kind List was given a term of T". Any label
counts, marked or reserved. The charge is the same 11 phlo.

- A list whose first element is an ordinary unforgeable name passes.
- A list with a term tag at a later position passes. Only the head is read.
- A tuple that starts with a term tag is a tuple. The rule is for lists,
  because only a list is a term's stored form.

### For Session S

`collection_kind::call(variable, kind)` gives the `EMethod`, as
`scalar_kind::call` does: the name, the variable as target, the kind's name
as the one argument, the variable's `locally_free`, `connective_used`
false. Wrap it with `prepend_expr(Par::default(), Expr { .. }, depth)`.

To put both tests on one value, nest the calls. `^elementGround` takes the
value that `^collectionOfKind` gives back.

### Tests

Unit tests in `collection_kind.rs`, 8. Reducer tests in
`rholang/tests/collection_kind_spec.rs`, 9, each played and replayed with
the error, the phlo spent and the list of charges compared:

1. each of the six kinds passes unchanged for 11 phlo;
2. each kind given as each of the five others is refused, 30 cases, and
   the error names the kind expected and what was found;
3. an integer, a string, a name and the empty process are refused and
   named;
4. a list of 51 elements, with names and sets in it, passes as `List` for
   11 phlo and is refused as `Set`;
5. the argument: none, two, an integer, `"list"`, `"Int"`;
6. out of phlo at the match step, for a value that would pass and for one
   that would not;
7. the name does not parse in source.
8. a stored term, ground, not ground, or a reserved leaf, is refused as
   `List` for 11 phlo and the error names its theory;
9. a list whose first element is an ordinary name passes, and so does a
   list with a term tag at the second place.

A change that let any collection pass as any kind made 2 of the 7 reducer
tests fail. It was reverted.

## Open

- Whether a zipper can hold a term that should be tested. It is passed
  whole, as specified.
- Decision 7's question for Session R.
- **Wiring.** Ruled (TD-46): Session R wires `^elementGround`. Nothing in
  the primitive changes for that.
- **The kind of an alias, when the mettail pin moves.** mettail's
  `G-5-scalar-kind` at `64079dfd` gives a category its scalar kind
  (`Category::scalar: Option<ScalarKind>`). The pin on this branch is
  still `caba9e1`, so that field is not here. When the pin moves,
  `scalar_kind::kind_of_sort` must take the kind from that field for every
  alias, the numeric carriers included, and its own reading of the carrier
  goes. Until then it gives nothing for the integer, rational, fixed-point
  and float carriers. This session did not move the pin and did not read
  the mettail branch.

## The second parser

The question was whether the parser that a deploy's language field selects
can write `^elementGround`. On this branch no such parser is selected.

- The deploy message has a field `language` (`CasperMessage.proto`, field
  12, "rholang or metta"). No Rust code in `models`, `casper`, `node` or
  `rholang` reads it. The only other `language` is in the REPL's request
  and the command line, and the REPL service does not read it.
- Every path from source text to a term goes through
  `compiler.rs`, `source_to_adt_with_normalizer_env`, which uses
  `rholang_parser::RholangParser`. Its callers are the casper runtime, the
  v6 executor, the interpreter, the REPL, the web API and the language
  server.
- A method name gets into a term in two places only: the method
  normalizer, which copies the name the rholang parser read, and the
  theory check, which writes the fixed names `slice` and `get`.
- The other readers of user text do not make method calls. The theory
  declaration parser makes a theory. A theory's term parser makes terms.
  The fill of a scalar slot (`f1r3lang_ground::written_value`) uses the
  same rholang parser. The term parser was not read from end to end; the
  statement rests on the two places above.

So neither name can be written by a deploy today. If a second parser for
deploys is added, its token for a method name must be checked against the
`^`. The test `neither_name_is_one_a_source_program_can_write` gives the
rholang parser four forms of a call for each name and sees each refused.

## The scalar kind test, `^scalarOfKind`

It replaces the form
`[x].nth({true: 0, false: 1}.get(x matches G))` for a hole at a scalar
sort. Ruled: the standard 10 phlo for the call and one match step, no new
schedule entry.

**For Session S: the call.** A method call on the value with one
argument, a string that is one of the 15 names in
`f1r3lang_ground::SCALAR_SORTS`:

```
EMethod { method_name: "^scalarOfKind", target: x, arguments: [GString("Int")] }
```

The names are `Bool`, `Int`, `String`, `Uri`, `ByteArray`, `Int32`,
`UInt8`, `UInt16`, `UInt32`, `UInt64`, `BigInt`, `BigRat`, `FixedPoint`,
`Float64`, `Float32`. The constant is `scalar_kind::METHOD`. The result is
the value, the same `Par`, so the call can stand where `x` stood.

- **What passes.** A value that is one scalar and nothing else, of the
  kind named: `f1r3lang_ground::scalar` and `sort_of`. A fixed-point
  number passes as `FixedPoint` at any scale.
- **What fails, and the text.** A value of another kind:
  "a hole of the scalar kind Int was given a value of the kind String".
  A value that is not a scalar: the same with "a list", "a tuple", "a
  set", "a map", "a path map", "a zipper", "an unforgeable name", "a
  process", "the empty process" or "an expression that is not a scalar".
  `scalar_kind::not_of_kind(expected, found)` makes the text.
- **A wrong argument.** An argument that is not one of the 15 names fails
  the deploy with "^scalarOfKind: the argument is not the name of a scalar
  kind". The wrong number of arguments fails as it does for any method.
- **The charge.** 10 phlo for the call, by the common path, then 1 match
  step, taken before the argument or the value is looked at. A test sees
  that a send with the call costs 11 phlo more than the same send without
  it, for each of the 15 kinds.
- **The alias.** The primitive takes a kind, not a sort. A sort of another
  name is tested as the kind of its carrier, and the caller gives that
  kind. `scalar_kind::kind_of_sort(sort, carrier)` gives it: the sort's own
  name when that is one of the 15, else `Bool`, `String` or `ByteArray` for
  a Boolean, string or bytes carrier, else nothing. This is the same
  mapping as `standing` in the theory check on
  `f1r3lang-ca/ground-integration`. The integer, rational, fixed-point and
  float carriers give nothing, because each has more than one rho kind;
  that is the theory check's rule and is not changed here. A sort's own
  name, such as `Flag`, is not a kind and is refused as a wrong argument.

Where it is: `rholang/src/rust/interpreter/scalar_kind.rs`, one entry and
one method in `reduce.rs`, and `rholang/tests/scalar_kind_spec.rs`. All are
behind `f1r3lang-ddl`. Nothing calls it yet.

### Tests

Unit tests in `scalar_kind.rs`, 8 (two added with the call's constructor
and the scalar beside a name): each of the 15 sample values against
each of the 15 kinds (it passes as its own and is refused as the other 14,
with both kinds in the text); fixed point at four scales; values that are
not scalars; the alias mapping; names that are not kinds.

Reducer tests in `scalar_kind_spec.rs`, 7. Each run is played, then
replayed from play's log, and the error, the phlo spent and the list of
charges are compared.

| Test | What it shows |
| --- | --- |
| `each_of_the_fifteen_kinds_passes_unchanged_for_eleven_phlo` | each kind passes; the value out equals the value sent with no call, byte for byte; one method call of 10 and one match step of 1; 11 phlo more than without |
| `a_value_of_another_kind_is_refused_and_both_kinds_are_named` | each sample as the next kind, and `Int` as six other integer kinds |
| `what_is_not_a_scalar_is_refused_and_named` | a list, a name, the empty process |
| `a_sort_of_another_name_tests_as_the_kind_of_its_carrier` | a sort `Flag` with a Boolean carrier tests as `Bool`; `Flag` itself is not a kind |
| `the_argument_is_one_name_of_a_kind` | no argument, two arguments, an argument that is not a string |
| `out_of_phlo_at_the_match_step_stops_before_the_value_is_looked_at` | with phlo for the call only, the deploy runs out of phlo whether the value is right or wrong |
| `neither_name_is_one_a_source_program_can_write` | the rholang parser refuses both names |

One check that the tests can fail: with the comparison of kinds replaced
by "any scalar", two of the seven reducer tests failed. The change was
reverted.

### What was run for the second primitive

With `f1r3lang-ddl`: the unit tests of both modules, 16 passed;
`scalar_kind_spec` 7; `element_ground_check_spec` 10; `seal_record_spec`
20; `guard_seal_spec` 17; `guard_replay_spec` 16. With the feature off:
`cargo check -p rholang` builds, and the last three pass with the same
counts. Not run: the rest of the `rholang` tests, any `casper` test, and
the node.

### For Session S: what changes at the call site

The old form is `tested_fill` in `compiler/theory_check.rs` on
`f1r3lang-ca/G-2-rule-4` (read at `6c7a3839`), called from `stored_value`.

1. **What `stored_value` keeps for each hole.** Today `tests` holds a
   type pattern: `scalar.filter(..).and_then(type_pattern)`. It should
   hold the kind's name, the `&'static str` that `scalar_sort` already
   gives: `scalar.filter(|_| !term_bound.contains(name))`.
2. **The call.** Where the template has
   `Some(pattern) => tested_fill(variable, pattern.clone(), *depth)`, it
   becomes one method call on the variable:
   `scalar_kind::call(variable, kind)` gives the `EMethod` (the name, the
   variable as target, the kind's name as the one argument, the variable's
   `locally_free`, `connective_used` false). Wrap it as `tested_fill` wraps
   its last expression, with `prepend_expr(Par::default(), Expr { .. },
   depth)`.
3. **What goes.** `tested_fill`, and `type_pattern` if nothing else uses
   it: the `EMatches`, the map `{true: 0, false: 1}`, the `get`, the
   one-element list and the `nth`.
4. **The failure text changes.** The old form fails in `nth` with
   "Error: index out of bound: 1". The new one fails with
   "a hole of the scalar kind K was given ...". A test that compares the
   old text must change, and replay compares the new text.
5. **The cost changes.** The old form pays two method calls (10 each),
   the lookup, the `nth` call, the match and two substitutions. The new
   one pays 11 phlo. Every cost a test pins for a term with a scalar hole
   changes.
6. **The stored bytes change.** The template is smaller. Where a term with
   a hole sits in a stored continuation, the continuation's bytes and so
   its hash and the state root change. Golden bytes and roots must be
   taken again.
7. **One difference in what passes.** The old test is `x matches G` with a
   type pattern, and the matcher's `single_expr` looks only at sends,
   receives, news, matches and bundles. So a value that is one scalar
   beside an unforgeable name, a connective or a conditional passes the
   old test as that scalar's kind. The new test uses G-1's `scalar`, which
   asks for one expression and nothing else, so that value is refused as
   "a process". This is the reading G-1's ground marker already takes of a
   scalar leaf. The unit test `a_scalar_beside_a_name_is_not_a_scalar`
   pins it. If the old behaviour is wanted, say so; it is one function.
8. **No change:** a fixed-point number passes at any scale, as the old
   pattern's wildcard scale did; the value is evaluated before the test,
   as before; a hole that names a term variable still gets no test.

The old form was read, not run: `theory_check.rs` of that branch is not on
this one.

### Limits

- The samples are one value of each kind. The test does not look at the
  value, only at its kind, so the limits of a kind (an unsigned value
  above its width, say) are not tested here.
- It was not run against the form it replaces. Session S should run its
  tests of the old form against the new call; point 7 above is the one
  difference found by reading.
