# G-4: the element ground check as a reducer primitive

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
   uses for labels that are not a user's (`^gnd`, `^nog`). The second
   parser, the one a deploy's language field selects, was not read. The
   primitive does not rely on being unreachable: it is safe for any deploy
   to call.
2. **The schedule entry is one match step**, `match_steps_cost(1)`, which
   is 1 phlo. The schedule has no entry named a simple-pattern match. Its
   comment says a match step is a pattern level or an element a split
   reads, which is what one visit is. `match_eval_cost` (12) is the price
   of evaluating a `match` process and was not taken.
3. **The call itself is also charged, as every method call is.** The
   reducer charges `method_call_cost`, 10 phlo, before any method runs.
   This primitive is left on that path. So one use costs 10 phlo and then
   1 for each value visited below the top. TD-43 names only the visits.
   **This needs a ruling.** If the 10 is not wanted, the call must be
   taken off the common method path, and a call on a value that is not a
   collection would then cost nothing.
4. **A path map is walked as its stored list.** The stored form,
   `EPathMap`, is one list of values. It has no separate path and value.
   Each stored value is visited in stored order, and one that is a
   collection is walked. The specification says "each path and then its
   value"; if the stored form is meant to be read another way, the count
   for a path map changes.
5. **A map entry is its key and then its value**, in stored order, as
   specified.
6. **A list with a remainder or the connective flag is not treated
   apart.** Such a list is a pattern and is not a value a hole holds at
   run time.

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

## Open

- The ruling on the method-call charge (decision 3).
- Session R's reading of a path map (decision 4).
- Whether a zipper can hold a term that should be tested. It is passed
  whole, as specified.
