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

`rholang/tests/f1r3lang_ground_leaves.rs`, 14 tests:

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

- Three more, described under "A rholang carrier under another sort name"
  and "The slot fill" below.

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
passing: `f1r3lang_ground_leaves` 10, `ground_value_encoding_spec` 4,
`f1r3lang_ddl_stored_value` 14, `f1r3lang_holes` 10, `f1r3lang_oslf` 9,
`f1r3lang_ddl` 5, `f1r3lang_where_e2e` 18, `f1r3lang_where_binders` 5,
`f1r3lang_theory_install` 21, `f1r3lang_admission` 7,
`f1r3lang_unwind_spec` 2, `f1r3lang_parse_limits` 7, `sort_check_spec` 39,
`theory_check_spec` 33, `where_condition_spec` 8; the 7 library tests
matching `f1r3lang`, `theory_check`, `where_check` or `sort_check`; in the
casper crate, `--test mod` filtered by `f1r3lang`, 10. `cargo check -p
rholang` with the feature off is clean.

## A rholang carrier under another sort name

Ruled 2026-12-21: such a sort is the ground sort; `Level = bool` is
`Bool`. A hole is ground at compile time when its sort is a ground sort
by name or the theory gives it a builtin carrier (`is_ground_sort` in
`f1r3lang_ddl.rs`). The test that pinned the failure of the first reading
is replaced by `a_sort_with_a_rholang_carrier_under_another_name_is_the_ground_sort`:
a term rebuilt from a hole of sort `Level` is stored ground.

## The slot fill

Built for Session B's slot form; `design/literal-handover.md` has the
interface and what is not wired. Two tests:
`a_written_scalar_is_the_value_rholang_makes_of_its_text` (24 texts over
the 15 kinds, 12 refusals) and
`a_slot_is_filled_with_the_written_value_and_the_term_is_what_a_hole_would_store`.
The rule "an integer label becomes `g_int`" is removed. A third test,
`a_text_that_makes_rholangs_compiler_panic_is_refused_by_its_text_and_kind`,
covers CA-28 in the fill; `rholang/tests/fixed_point_scale_spec.rs` (3
tests and 1 ignored, no feature needed) pins CA-28 in rholang's own
compile.

The confirmed reading of TD-43 is the one in
`design/element-ground-check.md`: each value below the top once.

## The ground check on a collection's elements

Design accepted and the charge ruled (TD-43). The specification for
Session Q is `design/element-ground-check.md`; Session Q built it on
`f1r3lang-ca/G-4-element-check`. The template piece that emits the call,
`element_checked`, is in `f1r3lang_ground.rs` with one test of its shape;
it is not wired into the theory check. That file also holds a correction:
the case the check is for cannot be made from source today. Two tests pin
the facts the correction rests on:
`a_hole_under_a_binder_is_refused_in_a_pattern_and_in_a_term_in_use` and
`a_term_with_a_bound_variable_that_escapes_it_is_stored_marked_ground`.
**Ruled (TD-46): the check is wired**, at every position of sort
`F1r3langTerm`, in the commit that wires the fill, when the pin moves.
The cost does not matter on the TestNets.

## What the marker must record for the check to mean something

Not built. For the day a hole may stand under a binder.

**Today.** Every constructor node is written `^gnd`. A bound-variable leaf
(`^dynamic-bound:n`) has no marker and counts as ground for the node
above it. mettail's writer does test for a bound leaf, but for the label
of its other codec (`^bound`), which the node's terms do not use. So the
marker says nothing, and that is correct only because no open term can be
made.

**Two meanings the marker could have.**

1. *No bound-variable leaf anywhere inside.* This is what mettail's other
   codec means by it. Under it `lam x . x` is not ground, and the check
   would refuse every term with a binder as an element. Too strong.
2. *Closed: no bound variable that reaches past the binders inside the
   node.* This is what the ruling means by "taken from under a binder".
   Recommended.

**What the writer must compute for meaning 2.** A yes or no does not pass
through a binder: `x` alone is open, `lam x . x` is closed. So the writer
needs a number while it writes, though it stores only the marker:

- a bound-variable leaf of index n needs n + 1 binders around it;
- a constructor node needs the most any child needs;
- a binder node needs that, less the variables it binds, and not less
  than 0;
- the marker is `^gnd` when the node needs 0, `^nog` otherwise.

The number is worked out bottom-up in the one pass that writes the term
and is not stored. In `lam x . lam y . mark(x)` the nodes `mark(x)` and
`lam y . mark(x)` then carry `^nog` and the outer `lam` carries `^gnd`.

**What changes with it.**

- Stored bytes, for a term in which a variable is used under a binder
  that is not its own: class 3. A term with no such use is unchanged.
- The test `a_term_with_a_bound_variable_that_escapes_it_is_stored_marked_ground`
  turns round, and so does the inner marker in
  `bound_variables_are_stored_as_de_bruijn_indices`.
- The check must count a bound-variable leaf that is itself an element as
  not ground. Today such a leaf is a list headed by a reserved tag and
  passes.

**What a yes or no cannot do, and needs a ruling then.**

- *Putting an open value back under a binder.* A hole under k binders
  filled with a value that needs d of them gives a closed term when d is
  at most k. The marker of the value says only that d is not 0. Either
  the marker becomes the number (a change to the stored form, against the
  ruling that it stays a yes or no), or a hole under a binder takes only
  ground values, or the value is walked when the term is built.
- *Moving an open value to another depth.* The indices count binders
  outward. An open term put under a different number of binders means
  another term. That is a question of the language, before it is one of
  the marker.

**Where it would be built.** In the pass that writes the marker, which is
mettail's (`assemble_positional_node`), or in the node's leaf pass after
it. The second keeps it in one repository.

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

## The kind of a value in a formula

Ruled on 2026-12-21 (TD-47, TD-51). `formula_kind` in `f1r3lang_ground.rs`
gives the kind of a ground value for a scalar formula: the sort name, and
for a `FixedPoint` also its scale. `1.5p1` and `1.50p2` are two kinds, as
`42` and `42i32` are. rholang errors on an ordering comparison of two
scales and answers false to `==`; `ground_ordering_spec` pins both.

It is not called yet. Session S refuses two literals of different kinds at
compile. A bound variable of another scale arrives at run time: the guard
does not hold, the COMM does not fire, the datum stays and the deploy does
not fail. That guard test is owed and is not written: it needs the formula
syntax and lowering, which are Session S's, and the scalar wiring.

The STE Check and the reference checker were not run on this section.

## State on the trunk pin (2026-12-21)

The branch holds `f1r3lang-ca/ground-integration-2` at `d7dcabe1b` by a
merge. The method name of the element check is Session Q's
`element_ground::METHOD`; this branch no longer has a constant of its own.

**The wiring is not done, and cannot be done as it was ordered.** The
order was to take the term from `dynamic_syntax_to_ground_term_with_slots`
and to pass the driver's table to the fill. The slots and the table
(`Parsed { term, literals }`) come only from the crate
`mettail-lalr-driver`. The node does not use that crate:

- `rholang/Cargo.toml` pins six mettail crates; the driver is not one.
- A term is parsed by `InstalledTheory::table.parse_template`, the
  installed parser of `mettail-prattail`. It returns every reading of a
  term (`WeightedParse`), has no slots, and decodes a literal to a native
  leaf (`^dynamic-integer:..`), which is what the five label rules read.
- `mettail_lalr` is used in one place: `grammar_admission` builds the
  table to refuse a grammar with conflicts, and drops it.

To get the table, the node's term parser must change to the driver. That
is more than the fill: a seventh pin, the table kept with the installed
theory, the driver's refusals in place of the parse limits and of the
"more than 64 parses" rule, and the callers in `f1r3lang_holes.rs` and
`sort_check.rs`, which read many readings and choose by sort.

## Collections: what the writer will do (not built)

For Session D's review. Nothing here is built; step 3 has not started.

- **Set and map.** The final pass will not order anything itself. It
  builds the rho value with rholang's own constructors,
  `ParSet::create_from_vec` and `ParMap::create_from_vec`, which the
  reducer uses for a set or a map written in rholang. The order and the
  treatment of a repeated element or key are then rholang's by
  construction. Byte tests against the value rholang stores for the same
  set or map written in rholang will pin it, with a repeated element and
  a repeated key among the cases. Which value a repeated key keeps is not
  run yet.
- **Bag.** rholang has no bag: no value keeps a repeated element with its
  count and has a canonical order. A set loses the count; a list keeps
  the written order. This needs a ruling before the writer can make a bag
  canonical. Until then the writer refuses `^dynamic-bag` by name.

The STE Check and the reference checker were not run on these sections.

## The reader and the checker's writer (2026-12-21)

Built on the trunk pin, with Session Q's `G-4-element-check` at
`218c6fea1` merged in for `^collectionOfKind`.

**The reader.** `scalar_term` gives the checker's own literal for `Bool`,
`Int` and `String`. For each of the other twelve kinds it gives the
application `^scalar/<Kind>` over one string literal, the lowercase hex of
the value's encoded bytes. `term_scalar` is the inverse; it refuses a hex
that does not decode to a value of the label's kind, that is not
lowercase, or that is not the canonical encoding, and it refuses
`^scalar/Bool`, `^scalar/Int` and `^scalar/String`. `Term::Other` is no
longer made for a ground value.

**The process leaf.** A process in a child position is stored under the
wrapper `[tag(^proc/1), P]`, as adopted; a node counts the wrapper as a
ground child. The reader gives `^process` over the lowercase hex of the
BLAKE3 hash of `P`'s encoded bytes, and keeps `P` in a table
(`Processes`) under that hash. The table lives for one check: `resolve`
makes it, and the engine and the schedule borrow it. With the table a
term is written back to the same bytes; without the entry a `^process`
leaf still matches another of the same hash, and is not written back to
the store's form. Nothing writes the wrapper yet: no hole or literal of
sort `F1r3langProc` is built. BLAKE3 is now a dependency of the `rholang`
crate under the feature.

**The checker's writer** (`f1r3lang_oslf.rs`, Session S's half; S
reviews). `reflect_term` and the three places that write inside a check
now pass what mettail writes through `value_leaves`, which replaces, in a
child position, a literal leaf, a `^scalar/<Kind>` node and a `^process`
node by the value the store holds. The pattern and the template take the
same pass, so both sides of a match are in the stored form. A value
captured by a variable, and a reduct, are read with the leaf reader. The
ruling said to call `written`; the pass is used instead because `written`
has no form for a variable, which a pattern holds, and because a literal
as the whole term keeps the form it had, which
`stored_terms_read_back_and_reflect_alike` pins. The price of a
substitution is now the encoded length of the stored form.

**Tests** (`f1r3lang_ground_leaves`): the label and hex of each of the
twelve kinds and nine refusals; the engine matches a leaf of each kind on
the equal value and fails on every other of 21 values, among them `0.0`
against `-0.0` and `42` against `42i32` and `42u8`; a variable binds the
leaf; a substitution gives the stored term and its price is the stored
length; the process leaf, its table, and the write back.

Owed: a `where` guard, played and replayed, whose condition spells such a
leaf. A condition cannot spell a `^scalar/<Kind>` leaf until the node
fills a condition's slots, which waits on Session S's parser switch.

## The fill of a hole at the element sort or a collection sort

`theory_check.rs` (Session S reviews). A rho variable in a hole was
refused as "not built yet" at every ground sort that is not a scalar.
Now:

- at `F1r3langTerm` the fill is `x.^elementGround()`;
- at a collection sort, by one of the six names or by a list, set, map
  or path map carrier, the fill is
  `x.^collectionOfKind(kind).^elementGround()`: the kind first, then the
  elements;
- the node above is marked ground, since the fill fails when the value
  is not;
- `F1r3langProc`, a bag carrier and a builtin carrier that is not a
  scalar alias are still refused as not built.

**No installed theory can reach this yet.** On this pin the element sort
and the six collection names are refused at install as reserved, so no
position has such a sort. `f1r3lang_hole_tests_spec` therefore tests the
fill itself: its shape for each of the three tests, and on the reducer,
played and replayed, that a ground value is stored bare, that a term that
is not ground is refused, that a set at a list sort is refused by kind
before its elements are looked at. Pinned costs: the element check on a
stored term adds 10 phlo; the kind test and the element check on a list
of two add 23.

## Bag, and a repeated key

`template_ground_term` refuses a term that holds a `^dynamic-bag` node:
"a term may not hold a bag: Bag is not a ground type, because rholang has
no bag value" (TD-33). Pinned with a theory that has a bag field and a
list field.

By running (`ground_value_encoding_spec`): a map written with a repeated
key keeps the **first** value, `{"a": 1, "a": 2}` is `{"a": 1}`; `union`
keeps the value of its argument; a set keeps one of each element; a set
and a map are stored in one order whatever the written order. The final
pass will hand the entries to rholang's constructor in written order, so
a repeated key in a term keeps the first value as it does in rholang.

## Who owns the name of the element sort

`ELEMENT_SORT` in `f1r3lang_ground.rs` owns `F1r3langTerm` until the pin
carries `mettail_grammar_core::ELEMENT_SORT`. `theory_check.rs` now uses
it. `sort_check.rs` keeps a copy of its own, because it is compiled
without the feature and `f1r3lang_ground.rs` is not.

The STE Check and the reference checker were not run on these sections.

## An expression guard over a bound fixed point (TD-51, 2026-12-21)

Ruled: a scalar formula is the existing rholang expression guard, and the
engine's `compare` is not built. `expression_guard_fixed_point_spec`
turns Session S's probe cases into asserting tests, played and replayed,
with the harness copied from S's `s_expression_guards.rs` at `703d2413`:

- `a == 1.25p2` on `1.25p2`, and `a != 1.5p1` on `1.50p2`, fire;
- an ordering comparison with a fixed point of another scale does not
  hold, and neither does its negation: no COMM, no deploy error, one
  guard charge, not starved;
- **an ordering comparison of two fixed points of one scale does not hold
  either, nor does its negation.** `a < 1.50p2` on `1.25p2` does not
  fire.

The last is not about the scale. By reading: a guard is not evaluated by
the reducer but by the crate `rho-pure-eval`, and its ordering comparison
(`cmp_binop` in `eval.rs`) accepts `Int`, `String` and `Bool` only. Every
other pair of values is an error, which a guard reads as "does not hold".
So the table in `ground_ordering_spec`, which runs the reducer, is not
what a guard does: the reducer orders thirteen kinds, a guard orders
three. Run for `FixedPoint`; read, not run, for the other nine.

The STE Check and the reference checker were not run on this section.

## Collections in the stored form (step 3, 2026-12-21)

Built with hand-made terms, as ruled: the pin does not carry the
predeclared productions. On this pin a theory can declare a `List` and a
`Set` field and the parse reaches the writer; a `Map` or `PathMap` field
with a separator does not install.

**What mettail writes, by running.** A list field is
`[tag(^dynamic-list), elements..]` with no marker. A set field is already
a rho set, in mettail's order, and the node above it is marked `^nog`.

**A ground child.** `is_ground_child` now accepts a rho list, tuple, set,
map or path map whose elements are all ground. An element is ground when
it is a ground child, or a bare process: anything that is not a list, not
a variable, has no free variable and no connective.

**The final pass** (`collections_final`). It runs last: after the leaf
rewrite in `reflect_stored_value`, after the hole rewrite when a term is
built, after the level shift of a receive pattern, and after the leaf
pass in the checker's three writers. It knows a collection by its label
or constructor and reads no grammar.

| In the term | Stored |
| --- | --- |
| `^dynamic-list(e..)` | the rho list |
| `F1r3langTuple(first, ^dynamic-list(rest..))` | one rho tuple, `first` then `rest` |
| `^dynamic-set(e..)`, or the rho set mettail made | the rho set from `ParSet`, rholang's order, one of each |
| `^dynamic-map(^kv(k, v)..)`, or a rho map | the rho map from `ParMap`; a repeated key keeps the first value |
| `^dynamic-pathmap(e..)`, `F1r3langPathMap(^dynamic-list(e..))` | the rho path map |
| `F1r3lang<Kind>(v)` with `v` a value of that kind | `v` bare |
| a process wrapper as an element | the process bare |

A cast over a value of another kind is left as it is. A marked node that
mettail marked `^nog` is marked `^gnd` when all its children are now
ground children; no marker is ever lowered. The pass changes nothing in a
term that holds no collection.

**The reader.** At a child position a rho collection reads as the term
above. Each scalar element reads under its cast, `F1r3lang` and the sort
name, all fifteen, also when it came through a hole. An element that is
neither a scalar, a collection nor a stored term reads as a bare
`^process` leaf and is kept in the table. A zipper does not read.

**Tests** (`f1r3lang_collections_final`, 8). Byte for byte against the
value rholang stores for the same expression: Session B's tuple rows
`(1,)`, `(1, 2)`, `(1, 2, 3)`, `(1, 2,)`; lists, nested; sets and maps in
another written order, with a repeated element and a repeated key; a map
of sets in a list. A tuple whose first element is a hole. The cast of
each of the fifteen kinds, and a cast of the wrong kind. The path map by
both forms. The reader's term for eight values, written back to the same
bytes, with the price of a substitution equal to the stored length; each
matched by the engine against itself and failing against the other
seven; a variable binding the whole collection.

**Where the node differs from the reference matcher** (Session B's cases
at `ea570b9f`):

- A set a pattern spells in another order, or with a repeated element,
  matches: both sides are made canonical before the match.
- A variable at an element position binds the bare value, read as the
  literal `1`, not as `F1r3langInt(1)`. The capture is read without its
  position. Writing it back gives the same bytes either way.
  Accepted as built on 2026-12-22. A set pattern matching in any order
  is ruled correct. A zipper is not read by the checker (TD-53).

**A hole inside a set** (run on 2026-12-22,
`f1r3lang_hole_in_a_set_spec`, for Session S). What was written here
before, by reading, was that the hole rewrite walks lists only, so a node
above such a set would be marked `^nog` and a free variable in it would
not be shifted. Neither is reached. A hole inside a set is refused at
compile, in a term that is built and in a receive pattern, also at the
top level: "the term has no stored form with its holes: ArityMismatch {
hole: \"x\" }". The refusal comes from mettail's reflection of a
pattern, before the hole rewrite. Three tests state what should happen
and fail on that refusal. A fourth, a control, passes through a real
parse: a hole inside a list, under another receive, matched and then
built with the hole twice, stored as the rho list and marked ground.

The STE Check and the reference checker were not run on this section.

## The wiring on the driver (2026-12-22)

On Session S's parser switch (`f1r3lang-ca/S-1-parser-switch` at
`722467b37`, merged in), pins at mettail trunk `1b456382`.

**What S had wired.** `read_template` gives the term and the driver's
table as `WrittenScalar { slot, kind, written }`, and the theory check
passes the table to `reflect_receive_pattern_with`. A scalar written in a
receive pattern, or in a term with a hole, was already filled.

**What this branch added.**

- The term is made by `dynamic_syntax_to_ground_term_with_slots`
  (`value_ground_term_with_slots` in `f1r3lang_ddl.rs`; the two callers
  in Session S's `f1r3lang_forks.rs` pass the slot numbers). A scalar
  under a binder was refused, "hole 0 is under a binder"; it is now
  stored.
- A term with no hole and a written scalar was written without the fill
  and stored the wrong bytes. `built` in `theory_check.rs` now fills it.
- The five label rules are gone. The store's writers no longer turn a
  native label leaf into a value; only a slot becomes a value. The
  checker's writer still writes the checker's own three literals,
  `Bool`, `Int` and `String`, as values, since its terms hold them.
- A scalar written in a condition's template is filled with its checker
  term, a literal or `^scalar/<Kind>` over the hex, in place of the
  refusal "is not built yet" (`f1r3lang_oslf.rs`).
- The slot fill walks into a set, a map, a tuple and a path map.
- The final pass stores `F1r3langList`, `F1r3langSet` and `F1r3langMap`
  as the rho value, as it does the tuple and the path map. The names
  come from `mettail_grammar_core`.
- `f1r3lang_ground_leaves` reads terms with `parse_template` and
  `template_term` of `f1r3lang_forks.rs`. Its test of the label rules is
  replaced by two: a native label leaf is no longer read as a value, and
  a literal written in a term is a slot and is stored as the value.
  `TemplateParse` now carries the written scalars.

**Tests, through real parses and deploys.**

- `f1r3lang_written_scalar_spec`: for each of the fourteen kinds with a
  written form, a closed term is stored byte for byte as the node over
  the value rholang stores for the same text; a pattern that spells the
  value matches it; a value of another kind is refused at the parse; the
  value under a binder is stored.
- `where_guard_spelled_leaf_spec`, played and replayed, the test owed
  since TD-51: a guard `t matches (G:E`c(v)`)` fires on the equal value
  and not on a neighbour nor on another constructor, for the fourteen
  kinds; `0.0f64` against `-0.0f64` and `1.50p2` against `1.5p1` are
  among the neighbours.
- `f1r3lang_collections_parsed_spec`: Session B's four tuple rows,
  lists, nested mixes and scalars at the element sort are stored as
  rholang stores the same value; a list and a set field of the theory;
  a term of the theory is not written at the element sort.

**On mettail `L-6-hole-in-a-set` at `fd638a8c`** (the last commit, the
seven pins moved): the three tests of a hole inside a set pass, with the
match on a set pattern, the level shift under another receive, and the
ground marker on the built term. Added there: a hole as a map key in a
pattern binds the key, a map is built with holes as key and value and is
marked ground, and a map of another value does not match; a set and a
map with written scalars, at the element sort and as a field of the
theory, are stored as rholang stores them, a repeated key keeping the
first value. On trunk `1b456382` a written scalar inside a set or a map
is refused with the same "ArityMismatch".

**Closed by TD-54** (ruled 2026-12-22). The reader gives a rho list as
`^dynamic-list` whether it was a list field of the theory or a
`F1r3langList` at the element sort: the store holds the same bytes for
both and the reader reads no grammar. The same holds for a set and a
map. The reader stays as built.

This is safe because a where-condition whose pattern looks inside a
collection is refused: on a typed channel, `c matches (box([X, Y]))` is
refused at compile as not a first-order term, so no pattern that spells
a collection reaches the checker to disagree with what the reader gave.
Two forms are accepted: the same shape in the receive pattern, and a
condition that names the collection as a whole, `c matches (box(XS))`.
The refusal is debt accepted for this tranche. It is retired, with
TD-37, when the node passes each position's sort to the reader. Session
S pins the refusal and the two accepted forms with tests.

The STE Check and the reference checker were not run on this section.
