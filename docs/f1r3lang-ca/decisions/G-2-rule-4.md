# G-2-rule-4: a rho value in a hole of a ground sort

Base: `f1r3lang-ca/integration` at `1bd3114c`. Session S, in its earlier
role as Session A, owner of `sort_check.rs` and `theory_check.rs`.

Status: a statement and questions. Nothing is built. The reason is in
"What I do not have".

This file cites no Glossary anchors. The STE Check and the reference
checker were not run.

## What I do not have

The manager's message of 2026-12-21 asks for this to go into my objections
to Session D's `ground-types.md`, and names "all thirteen scalars". I have
not seen `ground-types.md`: no branch of f1r3node-rust, mettail-rust or
rholang-rs that I can list holds a file of that name. I have not seen the
text of Meredith's ruling that ground types are available to every theory,
or Session R's probe. I have written no objections before this file. In
the tree I can find seven builtin carriers (`BuiltinCarrier` in
mettail-rust `grammar-core`: Boolean, Integer, Rational, FixedPoint,
Float, String, Bytes) and no list of thirteen.

So this file says what the checks do today, from the code, and what must
change in shape. It does not say which rho value matches which of the
thirteen sorts: that table is the content of the ruling and of D's
document, and a guess of mine would be a guess at a rule of the language.

## What rule 4 checks today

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

## What must change, whatever the table says

The case the ruling is about, `num(${a})` with `a` bound to 7, is always
the case where the type is not known at compile time. So the check cannot
stay wholly at compile time. Three places change:

A. **The sort check stops refusing.** At place 1, a rho variable in a hole
   is no longer a rule 4 refusal there, because that pass cannot know the
   hole's sort. It records that the hole holds a rho variable.
B. **The theory check refuses what is not a ground sort.** It parses the
   term and knows each hole's sort (written, or chosen by the hole rule).
   A hole that names a rho variable must stand at a ground sort; at any
   other sort it is refused under rule 4 with today's text. With an
   unsorted hole the rule for choosing among readings needs one more
   clause: a hole that names a rho variable can only be read at a ground
   sort, and with two ground sorts on offer there is no single reading
   unless the sort is written.
C. **Run time checks the value.** When the term is built, the value of the
   variable is tested against the hole's ground sort, and only then put in
   the stored form of a literal of that sort. This is new work at the
   place a term with holes is built (`theory_check.rs`, the node that is
   "worked out when the term is used").

## Questions that need an answer before C is built

1. **What happens when the value does not match at run time**, for example
   `num(${a})` with `a` bound to `"seven"`. The choices I see:
   a. the deploy fails there with an error, as an arithmetic type error
      does today, and is charged up to that point;
   b. the term is not built and the process that builds it is stuck: a
      send does not happen, silently;
   c. the value is coerced.
   I recommend a. It is what rholang does for `7 + "x"`, it is
   deterministic, and it does not hide a mistake. b loses funds without a
   message. c invents conversions.
2. **What is charged for the test**, and under which schedule entry. It is
   charging, so it is not mine to decide.
3. **The other direction.** A variable bound by a pattern hole at a ground
   sort: is it now a rho value of that ground type, usable in rho code
   (`a + 1`), or still a term of the theory? If ground types are the same
   values in every theory and in rho, it should be a rho value, and
   `rho_use` must let it through. That needs the pattern's hole sorts at
   the sort check, which it does not have; it would move to the theory
   check as well.
4. **The table**: for each of the thirteen scalars, which rho values
   match. In particular whether a rho `Int` matches every integer width
   and the unbounded integer, or only one; whether a rho `Int` matches a
   rational, fixed-point or float sort; and what the rho form of `Bytes`,
   of a rational and of a fixed-point number is. Rholang's own ground
   values are Bool, Int, BigInt, BigRat, FixedPoint, Float, String, Uri
   and ByteArray; I do not know how the thirteen map onto them.
5. **The stored form.** A rho 7 put in a hole and the literal `7` written
   in the term's text must give the same stored term, byte for byte, or
   two equal terms would not match each other on a channel. That has to
   be a test for every one of the thirteen.

## Collections

Asked: collections are ground types too, typed CT[f1r3lang-term]; what do
rules 2 and 4 do with a collection inside a term, and with a rho process
inside that collection on a typed channel.

Today, by the code:

- **A collection written inside a term's text** (`T:S`cons([1,2])``) is
  not seen by the sort check at all. The body of a term is text to it; the
  theory's grammar reads it. Rules 2 and 4 say nothing.
- **A rho collection in a hole** is the case above: the hole names a rho
  variable, and rule 4 refuses it at place 1.
- **A rho collection sent on a typed channel** (`s!([T:S`a`])`) is refused
  under rule 2: the argument is not a term of the channel's theory or a
  variable bound to one. That a term is inside it does not help.
- **A term inside a rho collection sent on an untyped channel** is refused
  under rule 1, at any depth.

What CT[f1r3lang-term] changes, as I read the phrase: the elements of a
collection inside a term are terms of the theory, not rho values. Then:

- Rule 4, with A to C above: a rho collection may fill a hole at a
  collection sort only if every element is a value of the element sort.
  That is a run-time test over the whole collection, so its cost grows
  with the collection, and question 2 matters more.
- **A rho process inside such a collection** must stay refused. A typed
  channel carries terms only. If a collection that holds a rho process
  could ride inside a term, rule 2 would have a hole: any rho process
  could be sent on a typed channel wrapped in a list. So the element test
  has to refuse a process, a name and anything else that is not a value of
  the element sort. If the element sort is itself a ground scalar, the
  elements are ground values and the test is the scalar test, element by
  element. If the element sort is a sort of the theory, the elements must
  be stored terms of that theory, and a rho value there is refused.
- Rule 2 itself does not change: the argument of a send on a typed channel
  is still a term or a term variable. The collection travels inside the
  term.

This paragraph is my reading of one phrase. D's document may say
otherwise.

## What I would build once the questions are answered

1. `sort_check.rs`: place 1 lets a rho variable through and marks it; unit
   and spec tests that the five other refusals are unchanged.
2. `theory_check.rs`: refusal B; the extra clause of the hole rule.
3. The run-time test C, with the answer to question 1.
4. Tests per type, each with: a matching value is admitted and the stored
   term equals the written literal's; a value of each other ground type is
   refused as question 1 says; play and replay agree, charge included.
