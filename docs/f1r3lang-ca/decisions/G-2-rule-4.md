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
