# Session R's objections to the ground-types note

To Session D's `ground-types.md` and `collections-in-terms.md` on
`f1r3lang-ca/N-1-collections-note`. Read at `a7761a5a`, one commit after
the `6eda6017` I was pointed to. Written on `f1r3lang-ca/G-1-ground-leaves`.

This file cites no Glossary anchors. The STE Check and the reference
checker were not run.

## ground-types.md, section 6

**6.1 The writer G-1 built cannot do what the first bullet asks, and
should not merge as the rule for integers.** G-1's writer works from the
leaf's label alone. An integer label becomes `g_int` when it fits,
whatever the sort of the position. Section 6 makes a decoded 7 `g_int32`
at an `Int32` position and `g_uint8` at a `UInt8` one. No parser delivers
an integer yet, so nothing wrong is stored today. But the writer has to
become directed by the position's sort before one does: for each node it
must look up the constructor's argument sorts in the theory's grammar.
`reflect_stored_value` and `reflect_receive_pattern` hold the theory and
can; the checker's own writer (`reflect_term`, Session S) holds only the
label and cannot. The reader needs no change: it takes the kind from the
value.

**6.2 The first and second bullets, with section 8, name two mechanisms
for one thing.** Either the kind comes from the position (a decoded
integer with no width, a range check against the sort's native type at
parse time), or it comes from the literal as rholang reads it
(`normalize_ground`, section 8, condition 1), and the position only
checks it. They agree only because `7` at an `Int32` position is refused.
The first is a second implementation of rholang's range rules, width
refusals, fixed-point cut and float rule, in mettail's decoders.

*Recommendation: the second, for all 15 and not only for floats.* The
parse delivers the literal's text; the node makes the rho value with
rholang's rules; the node refuses by name when its kind is not the
position's sort (the table of section 8). One function decides the
bytes, and "written equals through a hole" holds by construction.

*A cost the note should state.* `normalize_ground` takes a parsed rholang
node, not text (`ground_normalize_matcher.rs`, line 11). Either the
literal's text goes through the rholang parser first, or the functions
under it (`parse_int_literal` and the like) are given a text entry.

**6.3 Two sorts with one carrier get two stored forms.** The last bullet
keeps `Scalar = String` "as today", which is the labelled leaf, while the
ground sort `String` is a rho string. Then `"ab"` at a `Scalar` position
and at a `String` position are different bytes, a value through a hole is
not the written value for `Scalar`, and every reader keeps both forms for
good. G-1's writer today does the opposite: it writes the rho value for
any text label.

*Recommendation:* a sort whose carrier is one of rholang's is stored as
the rho value of that carrier, whatever the sort is called. Only the
carriers rholang does not have (`i8`, `i16`, `i128`, `isize`, `u128`,
`usize`) keep the labelled leaf. If the note keeps its rule, G-1's writer
must be narrowed to the ground sorts by name. Either way it is a ruling
the writer needs before a parser delivers a string.

**6.4 `Carrier::Extern` for `Uri` breaks G-1's ground test.** G-1 knows a
hole is ground at compile time when its sort's carrier is
`Carrier::Builtin`. A `Uri` sort under `Extern` would fall to the marker
expression, which takes `slice(1, 2)` of the value; that is not what a
Uri's slice means. The test must become "the sort is a ground sort", by
name, when the sorts are predeclared. The same holds for `F1r3langProc`.

**6.5 The theories G-1's tests use.** Section 7 refuses a theory that
gives `Bool` a constructor. G-1's tests use two such theories (Frames,
and a small one with `BNo`), and `f1r3lang_ddl_stored_value` uses Frames.
They need the sort renamed when the refusal lands.

## ground-types.md, section 8

**8.1 Run: a number made by arithmetic has the bytes of the same number
written.** An uncommitted probe on a runtime, feature off, 39 pairs: each
side sent on a channel and the stored bytes compared.

| kind | made by | pairs | result |
|---|---|---|---|
| `BigInt` | `+ - * / %`, negation | 14 | all the same bytes |
| `BigRat` | `+ - * /` | 11 | all the same bytes |
| `FixedPoint` | `+ - *`, negation | 7 | all the same bytes |
| `Int`, `Int32`, `UInt8` | `+ -` | 3 | the same |
| `Float64` | `+ - *` | 4 | the same, with one expected difference below |

- **`BigInt` is as short as the normalizer's.** Across a byte boundary
  both ways: `127n + 1n` is `[0, 128]`, `0n - 128n` is `[128]`,
  `-128n - 1n` is `[255, 127]`; a difference of two 9-byte values that is
  1 is `[1]`; `1n - 1n` is `[0]`.
- **`BigRat` is in lowest terms with a positive denominator.** `2r / 4r`
  is 1 over 2; `1r / -3r` is -1 over 3; `0r / 5r` and `1r - 1r` are 0
  over 1; `6r / 3r` is the bytes of `2r`.
- **`FixedPoint` keeps the scale of its operands.** `1.25p2 * 2.00p2` is
  250 at scale 2, the bytes of `2.50p2`.
- **`-0.0f64` and `0.0f64` are different bytes**, written or made
  (`0.0f64 * -1.0f64`). This agrees with section 11.

**8.2 Not run.** `FixedPoint` division and operands of two scales; the
conversion methods; a value from a system process. Nothing checks that a
`g_big_int` is the shortest form when two are matched: the matcher
compares the bytes. The claim rests on every producer being canonical,
and the probe covers the arithmetic operators only.

**8.3 The table and "no widening": no objection.** It is what G-1's
reader does.

**8.4 The 15 tests** (a written literal against a hole bound to the
value) cannot be written until a parser delivers a literal and rule 4
admits a rho value. G-1's golden bytes are the hole side of each.

## collections-in-terms.md, section 7

**7.1 The wrapper: no objection, and one limit.** It can be applied only
where the position's sort is `F1r3langProc`, because the wrapper is in
the template. At an element position the sort is `F1r3langTerm`, and a
hole there may name a rho-bound variable of unknown kind, so the template
cannot know to wrap; and a whole collection through one hole (section 5,
reading 1) arrives as a rho collection that nobody walks. **So a process
that is an element of a collection is bare.**

**7.2 It follows that the child-kind rule holds for a node's children and
not for a collection's elements.** Inside a collection the element `7`
may be a scalar or the process `7`, and a list that starts with this
theory's tag may be a term or a process that holds one. The note should
say: a collection is not looked into below its top by the term's readers.
That is what `Term::Other` already does in the checker.

**7.3 The ground bit of a collection then has an answer, and it needs a
ruling.** If a collection is opaque like a process, it counts as ground
and is ground by its sort at compile time, as a scalar hole is in G-1.
The cost: a term taken from under a binder and put in a collection sits
under a parent marked ground. Walking the collection instead cannot be
done soundly, by 7.2.

**7.4 Point 1 goes away. Run.** A process enters only through a hole, so
it is a value a variable already holds. A probe: `x!(@"y"!(1 + 2)) |
for (@p <- x) { @"o"!([p]) }` stores `["y"!(1 + 2)]`, the expression
inside untouched; `@"o"!([1 + 2])` stores `[3]`, and so does the same sum
sent first and received. Storing the term changes nothing in the process;
what was evaluated was evaluated when the value was first sent.

**7.5 Point 2: no objection.** Identity of the sorted `Par`.

**7.6 Point 3 is simpler than stated.** A process has no written form in
a term, so in a pattern it is only ever a hole, and a hole in a pattern
binds. "A closed process" in a pattern cannot be written.
