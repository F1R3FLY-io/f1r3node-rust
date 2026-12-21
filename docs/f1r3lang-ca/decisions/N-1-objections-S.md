# Session S's objections to the ground-types note

To Session D's `ground-types.md` and `collections-in-terms.md` on
`f1r3lang-ca/N-1-collections-note`, read at `a7761a5a`, one commit after
the `6eda6017` I was pointed to. Written on `f1r3lang-ca/G-2-rule-4`.
Numbered by file and section. Where I agree I say so in a line.

This file cites no Glossary anchors. The STE Check and the reference
checker were not run. Nothing here was run; both notes and Session R's
`G-1-ground-leaves` (at `161a731e`) were read.

## ground-types.md, section 5

**5.1 "A rholang carrier under another name is not the ground sort" is
not what is built, twice.** The last bullet says RegexNullable's
`Scalar = String` is a sort of the theory and not `String`. Session R's
ground marker (`is_scalar_sort`) and my rule 4 test
(`stands_at_a_ground_sort`) both go by the carrier, so both treat `Scalar`
as ground. The note must say which holds, in three places at once:
whether a `Scalar` leaf is stored as the bare `g_string`, whether a rho
string may fill a hole at `Scalar`, and whether the run-time test of
section 8 applies there. I prefer the note's reading, by name: then
"ground" is the fixed list of 22, the same in every theory, and a pass
with no theory loaded can decide it. It makes a rho variable at `Scalar`
a rule 4 refusal, and R's marker and reader must then not take a
`Scalar` leaf for a ground value.

**5.2 The refusal of a bare ground value belongs in the sort check, not
the theory check.** The note puts it in the theory check because "the
sort check runs before any theory is loaded and cannot know". Under the
collision ruling it can: a reserved name is the ground sort in every
theory that installs. In the sort check the refusal does not depend on
the build feature and is made before any parse. Session R's record names
the sort check too. I keep the note's text. Rule 2 for a term in use,
rule 4 for a pattern. `G-2-rule-4.md`, "After the five rulings", item 5.

**5.3 "Only when the theory mentions it" needs the hole's written sort
counted as a mention, or stated not to be one.** A program may write
`${x:Int}` against a theory with no production at `Int`. No position can
take that hole, so it is refused either way; the note should say with
which text, "unknown sort" or "no position of that sort", because it is
compared on replay.

## ground-types.md, section 7

**7.1 Agreed: a production into a ground sort is refused.** One
consequence the note does not draw. With no constructor of its own, the
only way into a ground sort from a term is a literal or a hole; the only
way out is an injection into a sort of the theory (`Scalar` into
`Pattern` is the present example). At such a place an unsorted hole is
read at the theory's sort, the more general one, and a rho variable in it
is then a rule 4 refusal until the program writes the ground sort in the
hole. That is what `G-2-rule-4` builds and tests. The other choice, to
read a hole that names a rho variable only at ground sorts, makes the
reading of a term depend on what its variables are bound to. I recommend
against it; the note should state the rule either way, since it is part
of how a term with a ground value is written.

**7.2 The tests that change with RegexNullable.** Mine are
`f1r3lang_rule_4_ground.rs` (all five use `Bool` or `Scalar`) and nothing
in `sort_check_spec.rs`, which uses no installed theory. I will adjust
the first on `G-2-rule-4` once `G-3-regex-sort` is published; say which
of the two repairs of section 7 it takes.

## ground-types.md, section 8

**8.1 Agreed: the table and no widening.** It is the answer to my
question, and it makes "identical stored bytes" a statement about one
value and not about a conversion.

**8.2 The second condition is a precondition of the test, not a note.**
"A value made at run time has one encoding" was not checked for
`g_big_int` and `g_big_rat`. If the reducer can produce two encodings of
one number, then a term built through a hole and the same term written
differ in bytes, and with them in the where-condition's equality and in
what a receive pattern matches. That must be run before the run-time
fill is switched on for those two sorts; until it is, I would switch the
fill on for the other 13 only.

**8.3 `FixedPoint`, "any scale".** Agreed as a type test. It means a
position of sort `FixedPoint` cannot ask for a scale; a theory that
needs one scale cannot say so. Recorded, not objected to.

**8.4 Who makes the test, and what it costs, is not in the note.** The
ruling says it is charged as a match against a simple type pattern and
paid by whoever builds the term. The note should say that it is a step
replay reproduces, and where it runs. `G-2-rule-4.md`, "C, restated",
gives two ways and recommends the compile-time rewrite into a `match`.
It is escalated there.

## collections-in-terms.md, section 3

**3.1 Point 1, rule 11.** Stated in full in `G-2-rule-4.md`, "After the
five rulings", item 3, with the ruling's four kinds at `F1r3langTerm`.
Built for a rho variable at a builtin or collection carrier; not built
for `F1r3langProc`, `F1r3langTerm` or a variable of another theory, which
wait for the sorts.

**3.2 Point 2, a typed channel through a process leaf: "where the process
is visible to it" is the wrong test.** At a hole there is only a
variable; the process is never visible there. The rule has to stand on
what the variable was bound from. Built on `G-2-rule-4`: a variable bound
by `match` or `let` from a process that mentions a typed channel, a term
or a term-bound variable is marked, the mark passes on, and a marked
variable is refused under rule 5 in a hole and in the payload of a send
on an untyped channel. A variable bound by a receive on an untyped
channel is clean, because what travels there was walked when it was
sent. So it stays rule 5, as the note recommends, and the rule is on the
binding.

**3.3 The same gap is in integration without any process leaf.**
`new s : T, c in { match {s!(T:X`a`)} { p => c!(p) } }` passed the sort
check before this branch, by my reading of the old code, and sends on an
untyped channel a process that mentions `s`. The branch refuses it. It
belongs on the inherited-bugs sheet.

**3.4 Point 3, "an element of a collection ... can be bound only to an
untyped variable": this lets a term travel untyped.** An element at
`F1r3langTerm` may be a term of a theory. If the variable it is bound to
is an ordinary rho variable, it can be sent on an untyped channel, and
rule 1 no longer holds: a term of T is outside every channel typed T.
Meredith's ruling d makes a variable bound at a ground sort or at the
process sort an ordinary rho value. It does not say so for
`F1r3langTerm`, and it should not. Such a variable needs a third
standing: it may fill a hole at `F1r3langTerm`, and it may be the target
of a `match` whose cases find out what it is (a term pattern of a named
theory, or a rho pattern for a ground value or a process); nothing else.
**This needs a ruling.** Until there is one I will build the receiving
side for ground sorts and `F1r3langProc` only.

**3.5 A term of the enclosing theory as an element.** By the ruling it
enters only through a hole, at `F1r3langTerm`. Then its sort within the
theory is forgotten at that position: taken out again, it is a term of T
of unknown sort. That is the same "unknown type" a hole variable has
today (T-3a, table row 2), so the sort check already has the standing
for it; I note it so that the stored form keeps enough to check the sort
again where the element is used.

## collections-in-terms.md, section 6

**6.1 The proposed refusal stops structural tests too.** The mechanism
described is R-11's: `lower_where` refuses a where-condition whose
subject sort reaches a collection sort, with "a where-condition on them
cannot be decided yet". The ruling allows structural tests. So the
refusal must be made per test and not per condition, and its text must
name the kind: "terms of S may hold a collection (P); a behavioral test
on them is not decided yet". `G-2-rule-4.md`, "After the five rulings",
item 4. Not built: no theory with a collection sort installs.

**6.2 Equality of two float leaves, two sets, two maps.** Whatever is
chosen, the where-condition's equality, the receive pattern's match and
the stored bytes must agree, or a guard will pass a term the receive
does not take. One sentence in section 7 saying that these three are one
relation would do.
