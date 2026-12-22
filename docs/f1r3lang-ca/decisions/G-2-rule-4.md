# G-2-rule-4: a rho value in a hole of a ground sort

Base: `f1r3lang-ca/integration` at `1bd3114c`. Session S, in its earlier
role as Session A, owner of `sort_check.rs` and `theory_check.rs`.

Status, 2026-12-21: the compile-time half is built (A, B, the rule 5 part
of b, and c). The run-time half (C), d and e are not built; "What is not
built, and why" says what each waits for. Five further rulings arrived
after the build; "After the five rulings" states what each changes.
Objections to Session D's two notes are in `N-1-objections-S.md`. Until C exists the theory check
stops a program that would need it, so nothing unsound can run.

This file cites no Glossary anchors. The STE Check and the reference
checker were not run.

## Rulings this is built to (Meredith, relayed by the manager 2026-12-21)

1. A value of the wrong type in a ground-sorted hole fails the deploy at
   that point with an error, as `7 + "x"` does.
2. The run-time type test is charged as the schedule charges matching a
   value against a simple type pattern, paid by whoever builds the term.
3. A process is a ground type: an opaque sort, working name Proc. It
   enters a term through a hole. F1r3langTerm is the union of theory
   terms, ground values and processes. Rule 2 stays as written; a process
   can sit only where the sort is Proc or F1r3langTerm.

And the five things to state and build, a to e, which the sections below
take in turn.

## What is built

### A. The sort check no longer refuses a rho variable in a hole

`sort_check.rs`, `holes_of_a_term_in_use`. The pass does not know a hole's
sort, so it cannot decide. It now does three things with a hole of a term
of theory T:

- a variable bound to a term of T: allowed, and the hole is noted
  (its place in the source and its name);
- a variable bound to a term of another theory: refused under rule 4, as
  before;
- a rho variable: allowed here, not noted.

The notes go to the theory check (`check_noting_term_holes`,
`with_term_holes`, `names_a_term_variable`). The direction is chosen so
that a lost note refuses: a hole the theory check cannot find among the
notes is treated as naming a rho variable, never as naming a term.

### B and c. The theory check allows a rho variable only at a ground sort

`theory_check.rs`, `holes_name_what_their_sorts_allow`, called when a term
with holes is built (`stored_value`). After the term is parsed and each
hole has its sort (written, or chosen by the hole rule):

- a hole that names a variable bound to a term of the theory: as before,
  at any sort;
- a hole that names a rho variable, at a sort whose carrier is a builtin
  scalar or a collection: allowed by the rule. Today it stops there with
  "hole `x` names a rho variable at the ground sort S; filling a hole at a
  ground sort from a rho value is not built yet", because C is not built;
- a hole that names a rho variable at any other sort: refused under
  rule 4, "hole `x` of a T:S term stands at the sort P, which is not a
  ground sort, and names a variable that is not bound to a term of theory
  T".

So rule 11 of `T-3a.md` now reads: a hole at a ground sort names a rho
variable or a variable bound to a term of the theory; a hole at a sort of
the theory names a variable bound to a term of that theory.

The process sort and F1r3langTerm are not in this test yet: no theory can
have them until the elaborator reserves the names, so the check goes by
carrier, not by name.

A pattern is not touched: every hole of a pattern binds, as before.

The rule 4 refusal for a rho variable at a sort of the theory is now made
by the theory check, after the whole program has passed the sort check. A
program with that fault and a later sort fault used to report the hole
first; it now reports the later one first.

### b. A typed channel does not leave through a variable

At a hole the process a rho variable stands for is not visible, so it
cannot be walked there. The rule is put on the binding instead.

- A variable bound by a receive on an untyped channel, by a contract's
  formals or by `new` is clean: what travels on an untyped channel was
  walked strictly when it was sent (rule 9).
- A variable bound by `match` or `let` from a process the check can see
  is marked if that process mentions a typed channel, a term, a variable
  bound to a term, or a marked variable. The mark passes on through
  further `match` and `let`.
- A marked variable may be run and used in code. It is refused under
  rule 5 in a hole of a term, and anywhere inside the payload of a send on
  an untyped channel.

The second refusal closes a gap that does not need a Proc sort and is in
integration today, by my reading of the code before this change:

```text
new s : T, c in { match {s!(T:X`a`)} { p => c!(p) } }
```

passed the sort check, and sends on the untyped `c` a process that
mentions the typed channel `s`. It is now refused under rule 5. The test
is `a_variable_bound_to_a_process_that_mentions_a_typed_channel_does_not_leave`
in `sort_check_spec.rs`: six ways to bind such a variable, four ways to
send it, and the hole.

When Proc exists, a process that fills a Proc hole is therefore one that
mentions no typed channel and no term, all the way down: either it came
over an untyped channel, or the check saw it and found it clean.

## What is not built, and why

### C. The run-time test, the charge and the failure

Not built; escalated. See "C, restated after Session R's leaves" below,
which replaces what this section said before R's branch was published.

### d. A variable bound by a pattern hole at a ground sort is a rho value

Not built. It needs the sort of a pattern's hole where the sort check
decides rule 4 for the variable's uses, and that pass has no sorts. The
plan is the mirror of A and B: the sort check lets a hole-bound variable
be used as a rho value and notes the use; the theory check, when it reads
the pattern, refuses under rule 4 at the noted place if the hole did not
stand at a ground sort or at Proc. At run time the value bound must be the
rho value and not a wrapped leaf, so this too waits for the leaves.

### e. The same stored bytes through a hole and written

Not built: it is a test of C against R's leaves.

## After the five rulings of 21 December (05:39)

Written after the build above; nothing in this section is built.

1. **The process sort is `F1r3langProc`.** Read `F1r3langProc` wherever
   this file says Proc. My objection to the name `Proc` is met.
2. **A ground type's name declared with another meaning is refused at
   install; no shadowing.** So a sort name among the reserved ones means
   the same thing in every theory, and a pass that has no theory loaded
   can go by the name. Two consequences for what is built here:
   - B tests "ground" by the carrier of the hole's sort (a builtin scalar
     or a collection), because no reserved name exists in the elaborator
     yet. Session D's note (ground-types.md, section 5, last bullet) says
     a rholang carrier under another name, RegexNullable's
     `Scalar = String`, is not the ground sort. Session R's marker on
     `G-1-ground-leaves` goes by carrier, as B does. My objection 5.1 asks
     for one answer. If the answer is "by name", B changes one function,
     `stands_at_a_ground_sort`, and a rho variable at `Scalar` becomes a
     rule 4 refusal.
   - RegexNullable's `Bool` has constructors and will not install. The
     tests in `f1r3lang_rule_4_ground.rs` use its `Bool` and `Scalar`;
     they change with Session D's `G-3-regex-sort`.
3. **Rule 11, restated in full.** Each hole of a term of theory T, where
   the term is used and not a pattern:
   - at a sort of T: names a variable bound to a term of T;
   - at one of the 15 scalar sorts or a collection sort: names a rho
     variable, whose value is tested when the term is built;
   - at `F1r3langProc`: names a rho variable, whose process mentions no
     typed channel and no term (b above);
   - at `F1r3langTerm`: names a variable bound to a term of any installed
     theory, T included, or a rho variable holding a ground value, a
     collection or a process.
   A term of any theory is a collection element only this way. The first
   three are built at the carriers that exist; the fourth waits for the
   sort. For the fourth the sort check must stop refusing a variable bound
   to a term of another theory in a hole and note it, as A does for a rho
   variable, and the theory check refuses it anywhere but at
   `F1r3langTerm`.
4. **Behavioral tests on a sort that holds a collection are refused by
   name; `lower_where` owns the refusal.** Not built: no theory with a
   collection sort installs (admission refuses it). R-11's refusal stops
   every where-condition on a sort that reaches a binder. This one must
   not: a structural condition is allowed. So the refusal is made per
   test, where `lower_where` lowers a behavioral test whose subject sort,
   or the sort of a variable it mentions, reaches a collection sort.
   Text, S the sort and P the production: "terms of S may hold a
   collection (P); a behavioral test on them is not decided yet". It
   differs from the text Session D proposed by naming the kind of test
   (objection 6.1).
5. **A bare ground value as the whole term is refused by name.** Decided
   with Session R's record (`G-1-ground-leaves.md`, open point 1, which
   names the sort check) against Session D's note (section 5, which names
   the theory check):
   - **Where: the sort check.** Ruling 2 makes it possible: the reserved
     names mean the ground sorts in every theory, so no theory need be
     loaded, the refusal does not depend on the build feature, and it is
     made before anything is parsed.
   - **What: a term or a term pattern whose selector's sort is one of the
     22 ground sorts or `F1r3langTerm`,** whatever its body, a body that
     is one hole included.
   - **Rule number:** rule 2 for a term in use, rule 4 for a pattern, as
     the other refusals at the edge of a typed channel are numbered.
   - **Text**, T the theory and S the sort: "T:S names the ground sort S;
     the top of a term on a typed channel must be a constructor of T".
     This is Session D's wording, kept so that there is one.
   - **Not built**, for one reason: until `G-3-regex-sort` lands,
     RegexNullable's `Bool` has constructors and `RegexNullable:Bool`
     terms are ordinary terms. Session R's `Lits` test theory has the same
     shape and falls under ruling 2 as well.

## C, restated after Session R's leaves

`f1r3lang-ca/G-1-ground-leaves` is now on the remote (read at `161a731e`,
not run by me). It settles two of the three things C waited for:

- the stored form of a ground value in a term is the bare rho value, so a
  filled hole stores the variable's value unchanged;
- the ground marker: R's change to `Rewrite` in `theory_check.rs` already
  takes a hole at a builtin-carrier sort as ground without looking inside.

What is left of C is the test itself: when the term is built, the value
of each such hole is matched against the simple type pattern of its sort
(ground-types.md, section 8, no widening); the match is charged to the
process that builds the term; a mismatch fails the deploy. **This is
escalated and not built**: it adds a charged step and a new way for a
deploy to fail, both of which replay must reproduce. Two ways to do it:

1. *A rewrite at compile time.* The send (or other use) that builds the
   term is wrapped in a `match` on the tuple of its ground-hole variables
   against the tuple of type patterns; the failing case is a process that
   raises the reducer's error. Charging then follows from the schedule
   with no new entry. It needs an expression or process that raises, which
   rholang does not have in source; the failing case would be one the
   normalizer builds directly.
2. *A checked fill.* A new expression form, "x as G", evaluated where the
   term's value is built. It needs a new entry in the stored form of
   expressions and its own charge.

I recommend 1: no new stored form, and the charge is the existing one for
the match, which is what ruling 2 of the first set asks.

## What rule 4 checked before this branch

`sort_check.rs` runs before normalization. It loads no theory and parses
no term text. It knows three things a variable can stand for: a rho value
(`Sort::Rho`), a typed channel, or a term of a named theory
(`Sort::Term`). It does not know the sort of a hole, unless the program
wrote one, and it does not use a written one.

Rule 4 is refused at five places:

1. **A hole of a term in use** (`holes_of_a_term_in_use`). Every hole
   `${x}` of a term of theory T must name a variable bound to a term of T.
   A variable bound to a term of another theory is refused; so is a rho
   variable: "hole `x` of a T:S term names a variable that is not bound to
   a term of theory T". This is the refusal Session R met. It is made for
   every hole alike: the check does not ask whether the hole stands at a
   ground sort.
2. **A rho variable sent on a typed channel** (`typed_input`): refused.
3. **A term variable where a rho term is required** (`rho_use`): in a
   process, in the payload of a send on an untyped channel, in an
   expression, as the subject of a match.
4. **A term variable used as a channel.**
5. In a seal, the same things are refused under rule 8.

What binds a variable to a term: a hole of a term pattern in a receive, a
`let` of a term, a match case that is a term pattern. Every hole of a
pattern binds its variable as a term of the pattern's theory, whatever
sort the hole stands at. So today a variable bound by a hole at a ground
sort cannot be used as a rho value either: `for(@T:S`num(${a})` <- s) {
c!(a + 1) }` is refused under rule 4 by `rho_use`.

A rho variable is anything else: a name or process bound by a receive on
an untyped channel, by `new`, by a rho pattern, by `match` on a rho value.
Its type is not known at compile time. Rholang has no static types; the
only rho values whose ground type the compiler can see are literals, and a
hole holds one identifier and nothing else (rule 7), so a literal cannot
stand in a hole.

## Tests

- `rholang/tests/f1r3lang_rule_4_ground.rs` (new, 5 tests), with
  RegexNullable, whose `Scalar` and `Bool` are builtin sorts: a rho
  variable at a ground sort, written or chosen, reaches the step that is
  not built; at `Pattern`, `NFrames` and `Computation` it is refused under
  rule 4 by name of the sort; an unsorted hole is read by the hole rule
  first; a variable bound to a term fills a hole as before; one hole of
  each kind in one term.
- `rholang/tests/sort_check_spec.rs`: the two cases that expected rule 4
  from the sort check for a rho variable in a hole now expect the sort
  check to pass (the ruling changed the rule); one new test for b.

There is no test per ground type yet: of the ground types only Bool and
String can be written as a sort in a theory that installs today, and C is
what a per-type test would exercise.

## Formatting

Stable rustfmt with the repository's configuration reports one difference
in `sort_check.rs` that was not there before: it wants the variants
`Channel` and `Term` of `enum Sort` on several lines once the enum has the
new variant. I did not apply it; it would reformat lines I did not change.

## Built after the manager's orders of 06:32 (C, ground by name and alias, the bare-ground refusal)

`G-3-regex-sort` (`ef81e4db`) and `G-1-ground-leaves` (`a41a1629`) are
merged into this branch. One conflict, the `Frames` theory in
`f1r3lang_ddl_stored_value.rs`; Session R's side (`noadmit Flag;`) is
taken, being the later of the two.

### What "ground" is (`standing` in `theory_check.rs`)

- one of the 15 scalar sort names: the scalar of that name;
- a sort under another name whose carrier is `bool`, `String` or `Bytes`:
  an alias of `Bool`, `String` or `ByteArray`;
- `F1r3langProc`, `F1r3langTerm`, a collection carrier, and a numeric
  carrier under another name: ground, and a rho variable there stops with
  "filling a hole at this ground sort from a rho value is not built yet".
  A numeric alias needs the carrier's width, which the grammar core's
  `Carrier` does not keep; the other three wait for their sorts;
- anything else is a sort of the theory, and a rho variable there is
  rule 4.

The ground marker Session R built went by name only
(`is_ground_sort`); it now uses the same test, so that an alias is
ground in both places. **This makes one of R's tests fail**, and I have
not touched it: `a_hole_of_a_sort_that_is_not_ground_by_name_keeps_the_marker_expression`
in `f1r3lang_ground_leaves.rs` pins that `Level = bool` is not ground.
Under the alias ruling it is. The test is R's to change.

### C: the run-time test

Where a term with holes is built, a hole at a scalar sort that names a
rho variable `x` is filled by this expression and not by `x`
(`tested_fill`):

```text
[x].nth({true: 0, false: 1}.get(x matches G))
```

`G` is the simple type pattern of the sort, the connective rholang's own
`Bool`, `Int`, `Int32` and so on normalize to; for `FixedPoint` it is the
fixed-point pattern with a wildcard scale.

- **A match:** the expression is `x`, unchanged, so the stored leaf is
  the bare rho value, which is G-1's stored form.
- **A mismatch: the deploy fails.** `nth(1)` on a list of one element is
  the reducer's error "Error: index out of bound: 1". Nothing falls
  through: there is no value for the term, so the send that would carry
  it does not happen. This is how the default branch errors. The text
  does not name the hole or the type; a readable text needs a way to
  raise an error from an expression, which rholang does not have.
- **Why an expression and not a `match` process around the send.** The
  term is normalized where it stands, as an expression in a send's
  arguments, an operand of `==`, a `let`. Wrapping "the use" would need
  every such place to hoist a process. The expression does the same
  thing at the hole. It is the form the ground marker already uses.
- **The charge, which is for Meredith to accept:** the type test is
  rholang's `matches`, charged as the schedule charges it (the
  substitution of target and pattern and the match). On top of it come
  the schedule's charges for one `get` on a two-entry map and one `nth`
  on a one-element list. So it is the ruled charge plus two fixed method
  calls, paid by the process that builds the term. No new schedule entry.
- A hole that names a variable bound by a term pattern is not tested: its
  value came out of a term at that sort.

### The bare-ground refusal (`top_is_a_constructor` in `sort_check.rs`)

A term or term pattern whose selector's sort is one of the 15 scalars,
`F1r3langProc` or `F1r3langTerm` is refused: rule 2 in use, rule 4 as a
pattern, text "T:S names the ground sort S; the top of a term on a typed
channel must be a constructor of T". By name only: an alias sort
(`T:Scalar`) is not caught here, because the sort check has no theory;
the six collection sort names are not in the list, because I do not have
them. Both are open.

### Tests

- `f1r3lang_ground_fill.rs` (new, 1 test over 15 cases): for each sort a
  theory `noadmit S = carrier;` with one constructor at S. The right
  value through a hole stores exactly the bytes of the node holding the
  value as rholang normalizes the same literal, and the node is ground.
  A value of a neighbouring type fails the deploy with one error and
  stores nothing. 13 scalar names and one alias (`Word = String`) pass.
  `ByteArray` is pinned as not read: today's term parser refuses a theory
  with a `Bytes` position. `Uri` has no carrier. "Written" here is the
  value written in rholang, not in the term: today's term parser reads no
  scalar literal, so e in the full sense waits for the parser switch.
- `f1r3lang_rule_4_ground.rs`: adjusted for `Flag`; the ground cases use
  `Scalar` and now compile.
- `sort_check_spec.rs`: one test for the bare-ground refusal, 17 sorts by
  4 places.

### d and TD-42: the receiving side (`bind_holes` in `sort_check.rs`)

A pattern hole whose sort is **written** binds by that sort:

- written at one of the 15 scalar names or `F1r3langProc`: the variable
  is an ordinary rho value (`a + 1`, `p`, `c!(p)`);
- written at `F1r3langTerm` (TD-42): the variable carries a mark of its
  own. It may be used in code and may fill a hole; it is refused under
  rule 5 anywhere inside the payload of a send on an untyped channel.
  This is a second mark, not the one built for `match` and `let`: that
  one must not fill a hole (a process leaf may not mention a typed
  channel), this one may;
- otherwise, as before, a variable bound to a term of the theory.

The sort check can go by the written name because the reserved names
mean the same in every theory. The theory check still reads the pattern
and refuses a written sort that does not fit the position.

**Limits.** The sort must be written in the pattern's hole: an unsorted
hole at an `Int` position, or a hole at an alias sort, still binds a
term variable, and `a + 1` is then rule 4. Lifting that needs the theory
in the sort check, or a second note passed to the theory check; not
built. A variable bound at `F1r3langTerm` that fills a hole reaches the
theory check as a rho variable, where `F1r3langTerm` is "not built yet".
A scalar-bound variable that fills a hole again is tested again when the
term is built, which it does not need.

Tests: two in `sort_check_spec.rs`; one in `f1r3lang_ground_fill.rs`
that receives `c(${a:Int})`, sends `a + 1`, and finds 7.

## After the manager's orders of 07:42

- `G-1-ground-leaves` merged again at `cb40df26`. One conflict, in
  `stored_value`: the ground marker now uses R's
  `f1r3lang_ddl::is_ground_sort`; the test of a rho value keeps `standing`.
- The six collection sort names (`List`, `Tuple`, `Set`, `Map`,
  `PathMap`, `Zipper`) are in the bare-ground refusal. A pattern hole
  written at one of them binds a marked variable, as at `F1r3langTerm`: a
  collection may hold a term of a theory, so it must not travel on an
  untyped channel. That is my reading of TD-42 for a whole collection; it
  was ruled for an element.
- **C is to be replaced** (TD-44): the ground-hole test becomes a reducer
  primitive built by Session Q, charged 10 phlo plus one match. The
  `nth`/`get` expression stays only until Q reports the name; nothing
  more is built on it.

### What the theory in the sort check would cost

Two things wait for it: a pattern hole with no written sort (or at an
alias sort) binding a rho value, and the bare-ground refusal catching an
alias sort (`T:Scalar`).

- The sort check runs on the parsed program before anything is loaded
  and without the build feature; `sort_check_spec` has 43 tests that
  name theories which do not exist. With the theory in it, the pass
  would need the lookup, and every one of those tests an installed
  theory or a second mode.
- To know an unsorted hole's sort the term must be parsed against the
  theory's table. That is the parse the theory check already does and
  charges for; done in the sort check too, each term is parsed twice, or
  the parse has to be kept and handed on.
- The order of refusals changes: a theory that is not installed, or a
  body that does not parse, would be reported by the sort check, ahead
  of sort violations later in the source.

The cheaper way to the same result keeps the sort check as it is and
passes a second note to the theory check, as A and B do for holes in
use: the sort check lets a hole-bound variable be used as a rho value
and notes the pattern hole and the place of use; the theory check, when
it reads that pattern, refuses under rule 4 at the noted place unless
the hole stands at a ground sort. The alias case of the bare-ground
refusal goes the same way: one test in the theory check where the
selector is resolved. Cost: one more list of notes, one check per
pattern read, and the same late-reporting of rule 4 that B already has.
No second parse and no change to the sort check's tests. I recommend
this and wait for the word.

## C replaced by the reducer primitive (TD-44)

`G-1-ground-leaves` (`f348e434`) and `G-4-element-check` (`20606d01`)
are merged. The fill of a hole at a scalar sort that names a rho variable
`x` is now the call

```text
x.^scalarOfKind("<kind>")
```

an `EMethod` with Session Q's method name and the kind as a string, the
kind being the sort's name or, for an alias, the scalar it is an alias
of. The `nth`/`get` expression and the type patterns are gone from
`theory_check.rs`. The call returns the same value or fails the deploy
with Q's text, "a hole of the scalar kind K was given a value of the
kind F".

`f1r3lang_ground_fill.rs` keeps its byte tests and now asserts that text
with the expected and the found kind for each of the 14 sorts it can
reach. It pinned no charge before and pins none now: through source
there is no second program that builds the same term without the test.
The 11 phlo are pinned at the primitive, with and without the call, in
Q's `scalar_kind_spec.rs`.

## The second note: a pattern hole with no written sort (approved 10:19)

The limit on d is lifted the cheaper way. The sort check is as it was
for every program checked without a theory.

- **Sort check.** A variable bound by a pattern hole whose sort is not
  written at a reserved name remembers its hole. Where such a variable
  is used as a rho value, the use is noted (the hole, the name, the
  place, and the untyped channel if it is inside a payload) and allowed.
  It does this only when the theory check will run (a theory context is
  present, with the build feature). Otherwise it refuses under rule 4 on
  the spot, exactly as before; `sort_check::check` never defers. That is
  why none of the 43 sort-check tests changed.
- **Theory check.** When it reads the pattern (`receive_pattern`) it
  settles the notes of each hole by the sort the hole was read at: a
  scalar, an alias of one, or `F1r3langProc`: allowed. `F1r3langTerm`, a
  collection, a numeric alias: allowed in code, rule 5 inside a payload
  on an untyped channel. A sort of the theory: rule 4, with the text the
  sort check uses, at the place of use.
- **Nothing is left open.** After normalization any note that no pattern
  settled is refused under rule 4 (`with_notes`). A pattern that is only
  ever normalized as a skeleton therefore refuses.
- A use other than as a rho value (the variable as the subject of a
  send, say) is not noted and is refused as before.

**The alias case of the bare-ground refusal** is in the theory check,
where the selector's sort is resolved (`top_is_a_constructor`): a term
whose top sort is ground by its carrier, `RegexNullable:Scalar`, is
refused with the same text, rule 2 in use and rule 4 as a pattern. It is
reported after the term is charged and parsed.

Tests: `f1r3lang_rule_4_ground.rs`, two (the note with `Scalar` and with
sorts of the theory; the alias refusal in use and as a pattern).
`f1r3lang_ground_fill.rs`, two: an unsorted pattern hole at `Int` and at
the alias `Word` gives `a + 1` and `b ++ "c"` at run time, and an
unsorted hole at a sort of the theory fails the deploy under rule 4; and
a scalar beside an unforgeable name (`"ab" | *u`) in a `String` hole is
refused by the primitive with "a hole of the scalar kind String was
given a process", and nothing is stored.

## A tuple as the whole term (ruled 12:22)

A tuple falls on the ground-value side. `Tuple` was already one of the 23
names in `GROUND_SORTS`, so the sort check refused it by sort name before
the ruling; nothing in the check changed. One test added,
`a_tuple_as_the_whole_term_is_refused_by_its_sort_name`: a written tuple,
one with a hole, a receive pattern and a match pattern, with the text
asserted whole; a tuple under a constructor of the theory passes.

## After the manager's block of 12:24

- **A whole collection bound at a collection sort is a marked variable**
  (TD-42, ruled). Kept as built. `sort_check_spec.rs` now also shows, for
  each of the six names, that the variable may fill a hole of a term sent
  on the typed channel and may be used in code, and that inside a list
  sent on an untyped channel it is rule 5.
- **A numeric alias** (`Small = i32`) is treated as marked, and a rho
  value cannot fill a hole at it, only until the pin moves: with
  `Category::scalar` it becomes a scalar of its kind. The test
  `a_numeric_alias_is_marked_and_not_filled_until_the_grammar_gives_its_kind`
  in `f1r3lang_ground_fill.rs` pins today's three answers and is the one
  to change then.
- **The alias refusal comes after the term is charged and parsed.**
  Accepted by the manager. The by-name refusal is made by the sort check
  before any parse; the alias one cannot be, because only the theory
  knows the carrier.
- **The skeleton: corrected, not pinned as reported.** I reported that a
  pattern normalized only as a skeleton refuses because its notes are
  never settled. Looking at where the skeleton is used, that was a fault
  of mine: the skeleton is the gate's reading of every deploy, the sort
  check defers there (a skeleton counts as an active theory check), and
  nothing settles the notes, so the skeleton of a valid program, one that
  uses a variable bound at a ground sort as a rho value, was refused
  under rule 4. `with_notes` now refuses unsettled notes only outside the
  skeleton. The skeleton is never run, and the real compile settles or
  refuses every note. Test
  `a_skeleton_leaves_a_hole_bound_variable_used_as_a_rho_value_to_the_real_compile`:
  the skeleton is made; the same program with no theory is rule 4 from
  the sort check; a use that is not noted (the variable as the subject of
  a send) is refused in the skeleton too.
