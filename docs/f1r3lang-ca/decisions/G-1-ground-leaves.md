# G-1-ground-leaves decisions

Base: `f1r3lang-ca/integration` at `1bd3114c`, mettail at `caba9e1`.
Session R. For review; Session D merges and owns `ground-types.md`.

This file cites no Glossary anchors. The STE Check and the reference
checker were not run.

## What was built

A ground scalar leaf of a stored term is the bare rho value in the child
position. Thirteen kinds: `GBool`, `GInt`, `GString`, `GUri`, `GByteArray`,
`g_int32`, `g_uint8`, `g_uint16`, `g_uint32`, `g_uint64`, `g_big_int`,
`g_big_rat`, `g_fixed_point`, `g_double`, `g_float32`.

| part | where | change |
|---|---|---|
| the scalar kinds, the node writer, the leaf rewrite | `f1r3lang_ground.rs` (new) | `is_scalar`, `node`, `written`, `scalar_term`, `term_scalar`, `scalar_leaves` |
| writer, stored values | `f1r3lang_ddl.rs`, `reflect_stored_value` | the leaf rewrite runs on what mettail's writer returns |
| writer, receive patterns | `f1r3lang_ddl.rs`, `reflect_receive_pattern` | the same, on the pattern |
| reader | `f1r3lang_oslf.rs`, `stored_term` | a bare scalar child reads as a literal |
| ground marker, compile time | `theory_check.rs`, `Rewrite` | a bare scalar child is ground; a hole whose sort has a builtin carrier is ground |

**The leaf rewrite.** mettail's writer still makes the list. Where a child
is the one-element list `[tag(^dynamic-..)]` of this theory and the label
decodes as a Boolean, an integer that fits `GInt`, a text, a big integer,
a big rational or a fixed-point number, the rewrite puts the rho value in
its place. A term with no such leaf is returned untouched, the same `Par`.
The unit label, the binder labels and an integer wider than `GInt` are
left as they are.

**The reader.** `Bool`, `Int` and `String` read as the checker's three
literals. The other ten read as `Term::Other` with a kind word (`uri`,
`bytes`, `int32`, `uint8`, `uint16`, `uint32`, `uint64`, `bigint`,
`bigrat`, `fixedpoint`, `double`, `float32`) and the value, so that
`written` gives back the same bytes. `stored_term` still reads the old
labelled leaf.

**The ground marker.** No change to the expression a node above a hole
carries. A hole whose sort is a ground sort **by name** (the 15 scalar
sorts of `ground-types.md` and `F1r3langProc`; `is_ground_sort`) is known
to be ground when the term is compiled, so it adds nothing to that
expression, and a term whose only holes are of ground sorts carries the
plain `^gnd` marker. The first version of G-1 asked for a builtin
carrier; the manager changed it to the name on 2026-12-21, so that `Uri`
under `Carrier::Extern` and the process sort are covered. The six
collection sorts are not in the list; that waits on a ruling. This is why the expression is not touched: it takes
`slice(1, 2)` of the value, which is not defined for a Boolean.

**In the child position only.** A bare scalar that is the whole value is
not read as a term, and a literal leaf that is the whole term keeps its
present form. Two tests of the checker hold a bare rho string to be "not
a term"; they pass unchanged. See open point 1.

## Tests

`rholang/tests/f1r3lang_ground_leaves.rs`, 8 tests:

- `golden_stored_bytes_for_each_scalar`: the bytes of `[Lit, ^gnd, v]` for
  16 values of the 13 kinds, under a fixed theory label, built with
  `node`.
- `every_scalar_is_a_ground_child_and_reads_back_to_the_same_bytes`:
  through `stored_term` and back through `written`, one at a time and all
  under one node; a variable child makes the node and the node above it
  not ground.
- `true_and_false_are_different_stored_terms`.
- `terms_with_no_builtin_are_unchanged_byte_for_byte`: Monoid, Frames
  (the regex frames) and Binders terms; stored value and receive pattern
  against mettail's writer called directly; `written` after `stored_term`
  gives mettail's bytes.
- `a_literal_leaf_from_a_parse_is_written_as_the_rho_value`: ground terms
  built with the labels a parse would deliver.
- `a_receive_on_true_does_not_consume_false_and_the_other_way_round`: on
  a runtime, four pairs of stored value and pattern.
- `a_term_rebuilt_from_a_hole_of_a_builtin_sort_is_stored_ground`: on a
  runtime, from source, `for (@Lits:E`flag(${b})` <- s)
  { out!(Lits:E`(flag(${b}),off)`) }`; the stored result is
  `[Both, ^gnd, [Flag, ^gnd, true], [Off, ^gnd]]` and reads back.

- `a_hole_of_a_sort_that_is_not_ground_by_name_keeps_the_marker_expression`:
  see "A rholang carrier under another sort name" below.

No parser delivers a scalar yet, so the term values are built directly.

`rholang/tests/ground_value_encoding_spec.rs`, 4 tests, no feature
needed: 55 pairs of a value made at run time and the same value written,
equal stored bytes (the arithmetic operators on all the numeric kinds,
fixed-point division and remainder, `toBigInt`, the byte and text
conversions); the exact bytes of six big integers and four rationals;
negative zero is not zero; operands of two scales or two kinds, a zero
divisor and `toBigInt` of a string give no value.

**Test theories.** The ruling refuses a theory that gives `Bool` a
constructor. Frames, here and in `f1r3lang_ddl_stored_value.rs`, now
calls that sort `Flag` with no carrier. The small theory `Lits` keeps
`Bool = bool` with no constructor of its own, which is the ground sort.

Run on the branch at its present head, feature `f1r3lang-ddl`, all
passing: `f1r3lang_ground_leaves` 8, `ground_value_encoding_spec` 4,
`f1r3lang_ddl_stored_value` 14, `f1r3lang_holes` 10, `f1r3lang_oslf` 9,
`f1r3lang_ddl` 5, `f1r3lang_where_e2e` 18, `f1r3lang_where_binders` 5,
`f1r3lang_theory_install` 21, `f1r3lang_admission` 7,
`f1r3lang_unwind_spec` 2, `f1r3lang_parse_limits` 7, `sort_check_spec` 39,
`theory_check_spec` 33, `where_condition_spec` 8. `cargo check -p rholang`
with the feature off is clean, and `ground_value_encoding_spec` passes
with it off. The casper tests filtered by `f1r3lang` (10) and the 7
library tests ran on the first version of the branch and not since; the
changes since are the ground test by name and tests.

## A rholang carrier under another sort name: today's behaviour

With the ground test by name, a sort such as `Level = bool` is not a
ground sort. A hole of that sort keeps the marker expression, which takes
`slice(1, 2)` of the value. Bound to a rho Boolean the run fails:
`MethodNotDefined { method: "slice", other_type: "bool" }`, and nothing
is stored. The test pins this. It cannot be reached from source today,
because no parser delivers a Boolean; it is reached once one does. The
ruling the manager has put to Meredith (such a sort is an alias of the
ground sort) removes it; until then the writer is as built.

## The ground check on a collection's elements: cost and place

Asked by the manager, for the ruling under consideration: a collection is
opaque and ground by its sort, and an element that is a theory term must
itself be ground, or the deploy fails there. Not built; read, not run.

**Where it sits.** At run time, at the place a term with holes is built:
step C of Session S's G-2-rule-4, the test of a hole's value. A collection
enters a term only there. It cannot be at compile time, because the
elements are not known then, and it is not needed on the receiving side,
because a stored term passed it when it was built.

**It is not a rho expression.** The marker test G-1 keeps for a term hole
is one expression. A test of every element of a list of unknown length is
a fold, and rholang has none to write in a template. It is a primitive of
the reducer, called from the template. That is Session Q's file.

**What it does.** It walks the collection: every element of a list, a
tuple and a set, every key and value of a map, every entry of a path map,
and the same inside a collection that is an element. For each element:

- one `EList` whose first element is a bare unforgeable name that decodes
  as a term tag of any theory, with a constructor's label: the second
  element must be that theory's `^gnd` marker. If not, the deploy fails;
- anything else passes: a scalar, a process, a reserved leaf.

It does not go into a term, because the marker already speaks for the
whole term, and it does not go into a process.

**What it costs.**

- One visit for each element and each nested collection. Nothing is
  hashed, sorted or read from the store.
- For an element that is a term: one decode of the tag's identifier, about
  100 bytes today and 33 under rung A, and one comparison of the marker,
  the same length. The marker's identifier is the tag's up to its last
  dot, then `^gnd`, so the two can be compared without building either.
- For any other element: a test of its kind.
- So the work is linear in the number of elements, whatever their size.
  A zipper was not looked at.

**What is charged** is Session C's. The ruling charges the scalar test as
one match against a simple type pattern; the like for a collection is one
such match for each element visited, paid by whoever builds the term. The
charge is then the bound on the walk.

**It refuses more than it must, on the safe side.** A process that is a
list starting with a tag and not marked ground is refused, though it is a
process. A term that is not ground deeper inside a process is not seen.

**Why the case is real.** A term is not ground when it has a bound
variable outside its binder. A pattern that looks under a binder,
`lam x . ${body}`, binds such a term.

## Sizes

`[Flag, ^gnd, leaf]` under an installed theory: 347 bytes with the present
leaf, 229 with a rho Boolean or a small integer, 238 with the largest
`GInt`, 231 with the string `"ab"`.

## For ground-types.md: telling the kinds of child apart

A child of a node is a `Par`. The rule below reads the kind from the
`Par` alone, in this order.

1. **Scalar.** One expression of one of the thirteen kinds and nothing
   else in the `Par`.
2. **The term's own structure.** One `EList` whose first element is a
   bare unforgeable name whose identifier decodes as
   `mettail.term.<this theory's label>.<label>`. The label then says what
   it is: a constructor (`[tag, marker, children..]`), or a reserved
   label that starts with `^` (a binder leaf, a bound variable, the
   present literal leaves).
3. **Collection.** One `EList` that is not case 2, or one `ETuple`,
   `ESet`, `EMap`, path map or zipper.
4. **Anything else** is not a stored term.

**Why a rho list cannot be taken for a node.** A node's list always starts
with a tag, and a tag is a bare unforgeable name. No element of a
`CT[f1r3lang-term]` collection is a bare unforgeable name: its elements
are nodes, scalars and collections. So a rho list of terms never starts
with a tag, and the empty list is a collection because a node has at
least its tag. A deploy cannot write that name: its identifier is the
tag text, and a `new` name is random. Only `EList` needs the rule; the
other five kinds are different expressions.

**This holds only while a bare unforgeable name is not itself a ground
value.** See Proc below.

**What the present code does with a rho list child** (read, not run):

- `stored_term` returns `None` when the head is not a tag. The collection
  case goes there.
- `Rewrite::node_at` in `theory_check.rs` takes every `EList` for a node
  and skips element 0 as the tag. For a rho list it would not look for
  holes in the first element. It must test the head first.
- The marker expression above a hole reads `v.slice(1, 2) == [^gnd]`. A
  rho list has no marker slot, so a hole bound to a collection reads as
  not ground whatever it holds. A collection is ground when every element
  is, and no one expression says that for a list of unknown length. The
  note must say where a collection's ground bit is kept. G-1's answer for
  scalars (ground by sort, at compile time) is right for a collection
  only if a collection of terms is always ground, and a term taken from
  under a binder is not.

**mettail already has a second answer.** Its positional codec, which the
node does not call, marks a collection with a reserved node,
`^collection/1/<kind>`, and its present writer gives AC collections no
marker and counts them as not ground. The note should choose between the
bare rho collection and the marked one knowing both exist.

## For ground-types.md: the process sort, F1r3langProc

Meredith named the sort `F1r3langProc` on 2026-12-21; "Proc" below is
that sort. A process as an opaque ground value is any `Par`. Bare in the child
position it is ambiguous with every other kind: the process `7` is the
scalar 7; the process `[a, b]` is a collection; a process that holds a
stored term is a node; `Nil` is the empty `Par`; and a process that is one
unforgeable name is the one thing rule 2 relies on never being a child.

**Recommendation: wrap it in a node with a reserved label.**

```text
EList[ tag(^proc/1), P ]
```

- It is case 2 of the rule above, told from a constructor by its label.
  No reader needs the grammar. It is told from a scalar (not a list),
  from a collection (the head is a tag) and from a constructor node (the
  label is reserved).
- A reader stops at the label and never looks inside `P`. That is what
  keeps the rule sound: whatever `P` holds, a tag or a marker or a bare
  name, it is not in a child position.
- The label has no marker slot, as the other reserved labels have none.
  It counts as ground. A hole of sort Proc is ground by its sort at
  compile time, as a scalar hole is in G-1.
- In a term with a hole of sort Proc the wrapper is in the template,
  around the variable. Nothing is added at run time. A pattern
  `[tag(^proc/1), x]` binds the bare process.
- A collection of processes wraps each element.
- Cost: one tag for each Proc leaf, 106 bytes today plus about 5 of list;
  33 under rung A of the ladder.

**Rejected.**

- *By the constructor's declared field sorts, with no mark.* No bytes, but
  every reader needs the grammar, `stored_term` has only the label, and
  the marker expression at run time has neither.
- *A rho bundle around `P`.* A few bytes and opaque to matching, but I did
  not run what the normalizer and the reducer do to a bundle inside a
  bundle, and a one-element tuple is a collection.

**Three things the note must rule, none run here.**

1. A send evaluates the expressions of its data, also inside a list. The
   process `1 + 2` in a term would be stored as `3`. Opaque then means
   "not looked into by the term's readers", not "kept as written".
2. Two Proc leaves are the same when the two `Par`s are the same after
   sorting. That is syntactic identity, not an equivalence of processes.
3. A process inside a term pattern: is a free variable in it a variable of
   the receive, or is a Proc in a pattern only ever a hole or a closed
   process?

Not built.

## Open points

1. **A scalar that is the whole value. Ruled by Meredith, 2026-12-21:** a
   bare ground value as the whole term on a typed channel is refused by
   name; the top of a term on a typed channel is a constructor of the
   theory. "Child position" stays strict, as built. **The refusal is not
   built.** Run on this branch with an uncommitted probe, each of these
   compiles with no error today:

   | source | today |
   |---|---|
   | `out!(Lits:Bool`${b}`)`, `b` bound by `flag(${b})` | compiles; would send the bare value |
   | `s!(Lits:Bool`true`)` | compiles; stores `[^dynamic-unit]`, 122 bytes, which does not read back |
   | `for (@Lits:Bool`${b}` <- s) { Nil }` | compiles |
   | `s!(Lits:Bool`no`)`, a constructor of the sort | compiles; stores `[BNo, ^gnd]`; allowed by the ruling |

   The first three are what the ruling refuses. The place is the sort
   check, which is Session S's file.
2. **The parser still gives a unit for `true` and `false`.** Through
   source, `flag(true)` and `flag(false)` are still the same 347 bytes.
   G-1 makes the store able to hold the difference; it does not make the
   parse deliver it.
3. **An integer label carries no width.** It becomes `GInt` when it fits.
   Which rho kind a sort's carrier maps to belongs in the note.
4. **The checker's own writer** (`reflect_term`, Session S) still writes
   the labelled leaf. It agrees with itself because `stored_term` reads
   both forms. Its substitution charge counts the labelled leaf, 122
   bytes, where the store now holds 4.
5. **The ten kinds beyond Boolean, integer and string** read as
   `Term::Other`, which the checker does not look inside and its writer
   does not write. A `where` guard over such a term was not run.
6. **A hole with no recorded sort** falls back to the marker expression.
   I found no way to bind a scalar to one, and did not prove there is
   none.
7. **Sort rule 4** still refuses a rho value in a hole.

## The Boolean confusion, for the inherited-bugs sheet

At integration `1bd3114c`, mettail `caba9e1`: install a theory with
`noadmit Bool = bool;` and `Flag . b:Bool |- "flag(" b ")" : E;`, then
deploy `new s : T in { s!(T:E`flag(true)`) | for (@T:E`flag(false)` <- s)
{ @"matched"!(1) } }`. The receive fires. `flag(true)` and `flag(false)`
are stored as the same 347 bytes, `[Flag, ^gnd, [^dynamic-unit]]`: the
parse gives a unit where the Boolean stood, before the node's writer runs.
`stored_term` returns `None` for either, so a `where` guard on such a term
never fires. Integer, big-integer and string literals do not parse at all
(a lexer error at the literal). Found by Session R on 2026-12-21 with an
uncommitted probe; G-1-ground-leaves does not fix it.
