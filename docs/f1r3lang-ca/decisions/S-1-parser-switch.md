# S-1-parser-switch: terms read by the table-driven driver

Base: `f1r3lang-ca/ground-integration-2` at `d7dcabe1`, with
`f1r3lang-ca/G-2-rule-4` at `ac085230` merged (the skeleton correction).
The fork is ported from `f1r3lang-ca/A-hole-forks` at `817ec2dc` as
files, not merged; `A-hole-forks.md` comes with it as the record of the
fork's design, its counts and the two TD-14 refusal texts.

Status, 2026-12-21: built and not finished. One behaviour difference
found by the whole suite stops it; see "Stopped on".

This file cites no Glossary anchors. The STE Check and the reference
checker were not run.

## What is built

1. **The seventh pin.** `mettail-lalr-driver` at trunk `8b49f09b` in
   `rholang/Cargo.toml` and `Cargo.lock`, in the `f1r3lang-ddl` feature.
2. **The table kept with the theory.** `InstalledTheory::term_table()`
   builds the LALR(1) table from the theory's grammar the first time a
   term of the theory is read and keeps it in the image, which the parser
   image cache keeps by the theory's hash. `grammar_admission` uses the
   same builder and still drops its table: admission runs before there is
   an image.
3. **Terms parsed by the driver.** `f1r3lang_holes::read_template` keeps
   its name and arguments and now reads through
   `f1r3lang_forks::read_template_forked`. Its two callers, the theory
   check (`theory_check::parsed`) and `lower_where`, are unchanged at the
   call. `TemplateReading` no longer carries the old parser's parse; it
   carries the scalars written in the term.
4. **The fork cap** of 64 branches and the body cap of 256 bytes are the
   ones `A-hole-forks.md` describes. The two TD-14 texts are in that file.
5. **What the fill needs** (for Session R): `TemplateReading.written` and
   `ForkedReading.written` are R's `WrittenScalar` list, one for each
   written scalar, with the slot named `^scalar<n>`, the kind by its sort
   name and the text as written. The theory check keeps it in `Parsed`
   and hands it to R's `reflect_receive_pattern_with`. The table is
   `InstalledTheory::term_table()`.
6. **A scalar written in a where-condition's template** is refused,
   "a scalar written in a condition's template (7) is not built yet": the
   condition's term has no place for a slot.

## Not built

- `Category::scalar` for numeric aliases.
- The old parse-limit texts and the "more than 64 parses" rule are still
  in the tree where the old parser's functions are; nothing calls them
  from the two call sites any more. They are to be removed with their
  tests once the difference below is ruled.
- Session B's element-position rule has not been checked against the
  fork.

## Stopped on: parentheses that no production declares

The whole rholang suite on this tree: 3,005 pass, 8 fail, 71 ignored.

Six of the eight are in `theory_check_spec.rs`, and they are one thing.
Its `SystemF` theory declares `(` only as the start of
`"(" "lam" x "." body ")"`. Its tests write terms such as
`(k (k y)) ((k y) (y k))`, with parentheses that group. The old parser
reads those parentheses as grouping in any theory. The driver follows the
table, which has no such production, and refuses: "the term's body does
not parse; it stops at byte 1 of the body, where one of these is
expected: `lam`".

This is a difference in the language, not in a text: whether a theory
gets grouping parentheses without declaring them. I have not changed the
tests and have not added a production to the theory. It needs a ruling:
either a theory declares its grouping, or the table builder gives every
sort a grouping production as the old parser did.

The other two:

- `f1r3lang_ground_fill.rs`: `ByteArray` was pinned as a sort today's
  parser does not read. The driver reads it, and the byte test passes for
  it. The pin is changed to none; the file passes again.
- `f1r3lang_parse_limits.rs`,
  `through_a_deploy_both_terms_are_deploy_errors_naming_the_term_and_the_limit`:
  it installs the juxtaposition System F with no declaration on `App` and
  expects the old parse limit. That grammar is not LALR(1), so there is
  no table, and the term is refused with the admission text. Not
  re-pinned: the whole file pins the old limits and moves with their
  removal.

## After the rulings and orders of 16:06 and 16:07

**Pins.** `f1r3lang-ca/P-2-pin-trunk` (`8cf6c7f4`) is merged; all seven
mettail pins, the driver's included, are at trunk `a4927571`.

**Grouping (ruled: a theory declares its own; the table builder adds
none).** The fifth behaviour difference at the switch: the old parser
read parentheses as grouping in any theory; the driver reads only what
the theory's productions declare.

- `theory_check_spec.rs`: the `SystemF` test theory gains
  `Group . inner:Term |- "(" inner ")" : Term;`. No assertion is changed.
  With it the grammar builds with no conflict: 19 states, 24 kernel
  items, 370 set unions, pinned in
  `the_test_theory_with_its_grouping_builds_with_no_conflict`.
- `a_parenthesis_the_theory_does_not_declare_is_refused` pins the
  refusal for `(k y) k` in the same theory without the production: "the
  term does not parse as a SystemF:Term: the term's body does not parse;
  it stops at byte 1 of the body, where one of these is expected:
  `lam`", and that the term is read once the grouping is declared.
- **Search of the tree.** Every term written between backticks in
  `rholang/tests`, `casper/tests`, `rholang/src` and `casper/src` whose
  body has a parenthesis, by theory: Binders, the Grounds theories,
  Lambda, Lits, Monoid, Overloaded, RegexNullable, SystemF, and the
  sort check's `T` (which is never parsed). Only `SystemF` in
  `theory_check_spec.rs` relies on grouping it does not declare; in the
  others every parenthesis belongs to a declared production, and their
  tests pass on the driver. The terms in `f1r3lang_parse_bound/` belong
  to the juxtaposition System F, which has no table at all.
- **One of the six still fails with the grouping declared**:
  `the_conversion_allowance_is_proportional_to_the_body`. It expects a
  40-deep term to exhaust the conversion allowance when the allowance per
  byte is cut to 1 unit of work. Read by the driver, the term converts
  within the base allowance, so the refusal does not come. I have not
  changed the assertion. It pins a cost of the old conversion from a
  parse; the new conversion is from the driver's term and does less.
  The allowance constants themselves are untouched. Whether the bound
  is to be re-measured is for the manager.

**`Category::scalar`.** `standing` takes the scalar kind of a sort from
the grammar's `Category::scalar`; the three carrier aliases it knew are
gone. A numeric alias is the scalar of its carrier. The test marked for
this change is replaced by `a_numeric_alias_is_the_scalar_of_its_carrier`:
`Small = i32` is filled from `7i32`, bound and used as `a + 1i32`, and
refused for an `Int` with "a hole of the scalar kind Int32 was given a
value of the kind Int".

**Not done.**

- *Removing the old parse limits and the "more than 64 parses" rule.*
  Nothing in the node's own code reaches them any more: the two call
  sites read through the fork. The functions stay because eight test
  files use them as helpers to parse a term
  (`f1r3lang_ddl_stored_value`, `f1r3lang_ground_leaves`,
  `f1r3lang_hole_forks`, `f1r3lang_holes`, `f1r3lang_oslf`,
  `f1r3lang_parse_limits`, `f1r3lang_theory_install`,
  `f1r3lang_where_e2e`, and `theory_check_spec` makes nine), four of
  them other sessions' files. Removing them means moving each helper to
  the driver, and `f1r3lang_parse_limits` (7 tests) is about limits that
  then no longer exist and has to be rewritten, not re-pinned.
- *Session B's element-position rule against the fork.* Not checked.

## After the orders of 17:15

**`f1r3lang_parse_limits.rs` is rewritten against the driver** (7 tests
before, 5 now). What each old test pinned, and what stands in its place:

| Before | Now |
|---|---|
| the 31-constant juxtaposition term stops at the item limit ("more than 7936 parse items") | a grammar that is not LALR(1) has no table; any term of it, `k` included, is refused with the admission text, "grammar-not-admitted: the grammar is not LALR(1), with 5 conflicts: ..." |
| the 201-constant term is refused for its length | the same refusal as above: the table is asked for before the length is looked at when there is none; with a table, the length comes first (next row) |
| a body of 257 bytes is refused before parsing, 256 is parsed | kept, same text; a 256-byte body that is not a term now reads "the term's body does not parse; it stops at byte 0 of the body, ..." |
| the worst 256-byte regex terms parse, with their parse counts | the same three terms are read; there is one reading and no count |
| more than 64 parses is an error whichever count stops it | seven unsorted holes in a row are refused with "parse limit: the term has more than 64 readings of its holes; write the sorts of its holes" |
| each parser limit (items, nodes, returned parses) returns an error | gone: the driver has none of the three |
| through a deploy, both System F terms are deploy errors naming the limit | through a deploy, four refusals are deploy errors naming the term, each charged: the two System F terms (no table), a 257-byte body, and a body that does not parse |

`parse_for_limit_tests` is removed from `f1r3lang_ddl.rs`; nothing else
used it.

**The old parser's other functions stay for now.** Eight test files still
call `parse_term_template`, `parse_term_template_readings` or
`template_ground_term` as helpers. Mine, to move next:
`f1r3lang_hole_forks`, `f1r3lang_holes`, `f1r3lang_where_e2e`,
`theory_check_spec`. Other sessions', by the tranche that added each
file, left to their owners: `f1r3lang_ddl_stored_value` (T-3d-0),
`f1r3lang_theory_install` (T-3c), `f1r3lang_ground_leaves` (Session R),
`f1r3lang_oslf` (O-5; I am not certain this one is not mine). The
functions, the three old limits and the "more than 64 parses" rule go
when the last caller does.

**Waiting on the pin.** Trunk `4e9e8055` has the `grouping` mark; the
driver there does not yet drop the grouping reduction, and no trunk head
with Session B's driver change has been reported. Until it is: the
`Group` production in the `SystemF` test theory stays unmarked; the
allowance test is not re-measured (the depth depends on whether the
grouping leaves a node); `NodeSchedule::comparison`, the
`Sorted::Compare` arm and the lock-file edge are not added; B's new
choice at an element position is not checked against the fork.

## The compile refusals on the expression-guard route (TD-47, TD-49)

`f1r3lang-ca/ground-integration-2` at `b7cd80da` is merged. In the one
conflict of substance, `standing` in `theory_check.rs`, the scalar kind
comes from `Category::scalar` as on this branch, and Session R's
collection kinds are kept.

Ruled 16:42: a ScalarFormula is rholang's expression guard; nothing is
lowered to the checker. `where_check.rs`, `comparisons_are_of_one_kind`,
is called for a guard that is not a where-condition, on a receive that
binds at least one variable from a term pattern. A plain rholang receive
is not looked at.

It walks the guard through every connective and comparison. For each
`==`, `!=`, `<`, `<=`, `>`, `>=` it takes the kind of each side when the
side is a scalar literal (a leading minus allowed) or a variable the
receive binds at a scalar sort; any other side has no known kind.

- **TD-47.** Both kinds known and different, or both FixedPoint with two
  known scales: "a comparison has the kind K1 on one side and the kind K2
  on the other; both sides of a comparison are of the same kind". The
  kinds are shown as Session R's `FormulaKind` shows them: "Int",
  "FixedPoint of scale 2". A bound FixedPoint has no scale at compile, so
  a bound variable against a literal of any scale is not refused here; it
  is TD-51's case at run time.
- **TD-49.** An ordering comparator with a side of kind Uri or ByteArray:
  "`<=` does not order values of the kind Uri; only == and != compare
  them".

Both are theory errors at the comparison's place in the source.

**The sort check and `==`.** A variable bound by a pattern hole with no
written sort, compared by `==` or `!=` with something that is not a
term, was refused under rule 4 by the sort check before the theory check
could say the hole stands at a scalar sort. When the theory check will
run, the sort check now treats that comparison as it treats `a < 5`: the
use is noted and the theory check settles it by the hole's sort.

Test: `a_comparison_in_a_guard_is_refused_at_compile_for_its_kinds` in
`f1r3lang_ground_fill.rs`, five refusals with their texts and four
guards that compile.

Not covered: arithmetic. `a + 1 < 5i32` has no known kind on its left
and compiles.

## After the orders of 22 December, 01:30

**The test files are off the old parser's helpers.** Three functions in
`f1r3lang_forks.rs` take their place and read through the driver:
`parse_template_readings`, `parse_template` (one reading, or "expected
one parse, found N") and `template_term` (the ground term and what the
conversion used). They do not apply the 256-byte cap, as the old test
helpers did not. `value_ground_term_used` in `f1r3lang_ddl.rs` is the
conversion with its use reported; `value_ground_term`, which the fork
calls, now goes through it, and so refuses a bag as the old conversion
did. That refusal was missing from the switch until now.

Moved: `f1r3lang_ddl_stored_value`, `f1r3lang_hole_forks`,
`f1r3lang_holes`, `f1r3lang_oslf`, `f1r3lang_theory_install`,
`f1r3lang_where_e2e`, `theory_check_spec`. Left: `f1r3lang_ground_leaves`
(Session R's). The old functions stay in `f1r3lang_ddl.rs` until that
file moves.

Pins that moved with the helpers, all in `f1r3lang_ddl_stored_value.rs`:

| Test | Pin | Before | Now |
|---|---|---|---|
| `the_smallest_allowance_on_a_theory_with_binders_and_on_nested_terms` | binders, 129 marks (work, bytes) | 4,005, 20,866 | 1,306, 4,150 |
| same | nested chain of 129 | 4,006, 20,867 | 1,307, 4,151 |
| same | nested spine of 130 | 4,424, 21,029 | 1,317, 4,183 |
| `parses_that_differ_are_still_an_ambiguity` | the refusal's text | "expected one parse, found 2" | "grammar-not-admitted: the grammar is not LALR(1), with 2 conflicts: reduce-reduce conflict in state 1 on `)`, between A and B; no declaration resolves it; reduce-reduce conflict in state 1 on the end of the term, between A and B; no declaration resolves it" |

The first three are the smallest conversion allowance that converts a
term of about 130 nodes. Converting the driver's term takes about a third
of the work and a fifth of the bytes that converting the old parser's
parse took. The allowance constants are not changed; they are now that
much more generous, which is also why
`the_conversion_allowance_is_proportional_to_the_body` no longer
exhausts at depth 40.

In `f1r3lang_hole_forks.rs` the test that compared the driver with the
old parser over 60 closed terms of 6 theories can no longer ask the old
parser. It is renamed `every_theory_gives_one_parse_for_each_closed_term`
and pins the driver's side alone: 52 read with one parse, 8 refused, and
the two terms the old parser refused, `.*?` and `.**`, read as before.
The comparison itself is recorded in `A-hole-forks.md`.

**The hole rewrite walks rho collections** (from Session R).
`Rewrite::node` in `theory_check.rs` walked stored nodes, which are
lists. It now also walks a rho set, tuple, map (keys and values) and
path map: each element is rewritten as a list's children are, a
collection in a term in use is ground when all its elements are, and its
free-variable marks are recomputed; in a second pattern of a receive the
free variables inside are level-shifted. **Not run against a collection**:
this branch has no theory with a collection sort that it can install and
no test with one. Session R's `f1r3lang_collections_final` is the test.

**"tag a a".** The refusal's list of what is expected is the driver's
own list, sorted. At this branch's pin the driver still includes the end
of the term; with Session B's correction the text follows at the pin
move, and the pinned text in `f1r3lang_hole_forks.rs` changes then.

## On mettail trunk `1b456382` (22 December, 03:14)

`ground-integration-2` at `cf4b32d8` is merged (Session R's collections,
Session Q's guard comparison); no conflict. All seven pins are at trunk
`1b456382`.

- **The lock-file edge**: `mettail-oslf-image` depends on
  `mettail-grammar-core`; `Cargo.lock` has it.
- **`NodeSchedule::comparison`** is rholang's `comparison_cost()`, 3. No
  comparison reaches the node's checker: a scalar formula is rholang's
  expression guard (ruled 21 December), so this price is never charged.
  It is rholang's base price for a comparison and not the per-kind prices
  of Session Q's `comparison.rs`, which price two rho values; the
  checker's sides are its own terms.
- **`Sorted::Compare`** in `unserved` answers with the mixed-guard text,
  which is now one constant, `MIXED_GUARD`, used there and in
  `where_check.rs`.
- **Grouping.** The `SystemF` test theory's production is
  `Group . inner:Term |- "(" inner ")" : Term grouping;`. It leaves no
  node. The counts are unchanged, 19 states, 24 kernel items, 370 set
  unions, and it builds with no conflict. All of the file's tests but the
  allowance test passed with no assertion changed.
- **The allowance test, a ruled re-measurement.** Assertions unchanged.
  The input was a nest 40 deep, `(k (k ... y))`, 164 bytes. It is now 127
  constants applied in a row, `k k ... k`, 253 bytes. Depth alone cannot
  do it any more: a body is at most 256 bytes, a nest costs 4 bytes a
  level, and by the pins in `f1r3lang_ddl_stored_value.rs` a term of
  about 130 nodes needs about 4,150 bytes of conversion, under the 4,096
  of the base plus 1 a byte. The row of constants has about twice the
  nodes in the same bytes and exhausts both the work and the bytes
  allowance when either is cut to 1 a byte. I did not search for the
  smallest row that does.
- **"tag a a"**: the driver's list no longer has the end of the term; the
  pinned text is "... where one of these is expected: a hole of sort Int,
  a literal of sort Int".
- **Session R's `f1r3lang_collections_final`**: 8 pass on this tree.
- **A hole at an element of a collection, against the fork.** Test
  `an_unsorted_hole_at_an_element_of_a_collection_is_forked_like_any_other`,
  with `List(E)` and `List(F1r3langTerm)` positions. In each case the
  driver offers no choice here: one branch, one reading. What the fork
  got wrong was after the parse: the hole rule did not see into a
  collection, so the reading gave no sort for a hole that is an element,
  and the theory check would then have treated the hole as standing
  nowhere. `hole_sorts` in `f1r3lang_holes.rs` now gives an element of a
  list, set or bag the collection's element sort, and an entry of a map
  its key and value sorts. The three cases read `h` at `E`, at
  `F1r3langTerm`, and `g` at `E` with `h` at `F1r3langTerm`. The map case
  is written from the shape I expect of an entry (a node of two children)
  and is not run: I have no theory with a map position that installs
  here.

### For Session R: what the fill needs

In `rholang::rust::interpreter`:

```rust
// f1r3lang_ddl.rs: the LALR(1) table of an installed theory, built on
// first use and kept in the theory's image.
impl InstalledTheory {
    pub fn term_table(&self) -> Result<&mettail_lalr::Table, String>;
}

// f1r3lang_forks.rs: the reading the hole rule chose.
pub struct ForkedReading {
    pub term: GroundTerm,
    pub sorts: BTreeMap<String, String>,   // hole name -> sort
    pub written: Vec<WrittenScalar>,       // one for each written scalar
    pub counts: ForkCounts,
}
pub fn read_template_forked(
    theory: &InstalledTheory,
    table: &mettail_lalr::Table,
    order: &SortOrder,
    choice: HoleChoice,
    root: (CategoryId, &str),
    pieces: &[RuntimeTemplatePiece],
    holes: &[RuntimeTemplateHole],
    names: &BTreeMap<u32, String>,
    body: usize,
    allowance: ReflectionAllowance,
) -> Result<ForkedReading, String>;

// f1r3lang_holes.rs: the same through the theory's own table; this is
// what the theory check and lower_where call.
pub struct TemplateReading {
    pub term: GroundTerm,
    pub sorts: BTreeMap<String, String>,
    pub written: Vec<WrittenScalar>,
}
pub fn read_template(
    theory: &InstalledTheory,
    order: &SortOrder,
    choice: HoleChoice,
    root: (CategoryId, &str),
    pieces: &[RuntimeTemplatePiece],
    holes: &[RuntimeTemplateHole],
    names: &BTreeMap<u32, String>,
    body: usize,
    allowance: ReflectionAllowance,
) -> Result<TemplateReading, String>;
```

The driver's own `Parsed` (its term as a `DynamicValue` and its
`GroundLiteral` list) does not leave the fork: the fork turns each
`GroundLiteral` into a `WrittenScalar { slot, kind, written }`, with
`slot` the name `^scalar<n>` that stands for it in `term`, `kind` the
literal's `ScalarKind::sort_name()`, and `written` its text. In the
theory check the list is `Parsed.written`, already handed to
`reflect_receive_pattern_with`. If the fill needs the `GroundLiteral`
itself (its span or its `ScalarKind`), say so and `Reading` will carry
it.

## The `f1r3lang_where_e2e` harness charges storage as the node does

On the manager's word, 22 December. After each `prepare`, on play and on
replay, the harness calls `cost.charge_storage_left_in_space()`, as the v6
executor does (`casper/src/rust/v6/executor.rs`, on play and on replay).
Before, its totals were measured under a storage rule the node does not
use, and under that rule the refund of a theory install that waits for
its answer could go to either of two accounts (CA-33, Session Q's
finding), which is where the harness's intermittent failure came from.
Under the executor's rule a refund goes to the seal recorded at the send.

Nothing in the file is re-pinned: it pins guard charges, the seals' work
and that play and replay agree, and none of those moved. The totals it
does not pin did move, in 35 of the 60 deploys its tests make: every
theory install by -205 cost and -820 booked, one deploy by -205 and -716,
and 18 others in booked phlo only, between -103 and +837.

Thirty runs of the file's 18 tests at once, on this two-core machine,
after the change: 30 of 30 pass.

## TD-54: a where-condition whose pattern looks inside a collection

Ruled 22 December: refused, as debt for this tranche; retired with TD-37
when the node passes each position's sort to the reader. Nothing is
changed in the node for it; three tests in `f1r3lang_where_e2e.rs` pin
what it does, on one theory with a `List(E)` position:

- `a_condition_whose_pattern_looks_inside_a_collection_is_refused`: the
  condition's template `box([${_},${_}])`, and also `box([z,y])`,
  `box([])` and `wrap(box([${_}]))`, is refused at compile with
  "where-condition: the template is not a first-order term". The refusal
  is for any template with a collection in it, closed or not.
- `a_receive_pattern_may_look_inside_a_collection`: the same shape as
  the receive's own pattern, `box([${x},${y}])`, compiles and takes the
  datum `box([z,y])`.
- `a_condition_may_name_what_holds_a_collection_as_a_whole`: the
  condition `c matches (wrap(${_}))` compiles and holds on the datum
  `wrap(box([z,y]))`.

The last is not quite the ruling's `box(XS)`. In a theory as the
elaborator admits it here, a list position is written with its
separator, `xs.*sep(",")`, and has no place where one variable can stand
for the whole list; so the test names the term that holds the collection
with one wildcard. A wildcard in a condition's template is written
`${_}`.

Seen while writing these and not followed up: in a receive of two binds,
a where-condition whose template uses a variable bound by the other
bind's pattern compiles and then fails the deploy at run time with
"Substitute error: Illegal Substitution". Not run on integration.

## The map case of the element-position check

Run with a theory `Mapped` whose one collection production is `M . m:Map(K, V) |- "{" m.*sep(",") "}" : E`. The driver reads an entry as `key:value`, and entries are separated by the declared separator. An unsorted hole written at a key gets the sort K and one written at a value gets the sort V, in one branch, both when the entry is all holes and when each entry has one hole. Pinned by `an_unsorted_hole_at_a_key_or_a_value_of_a_map_has_its_sort` in `rholang/tests/f1r3lang_hole_forks.rs`. The branch of `hole_sorts` for three-part sorts needed no change.
