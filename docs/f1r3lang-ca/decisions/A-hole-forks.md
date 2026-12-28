# A-hole-forks decisions

Base: `f1r3lang-ca/integration` at `0aa713c0`. Session S, in its earlier
role as Session A. On a branch of its own; nothing here is switched on.

This file cites no Glossary anchors. The STE Check and the reference
checker were not run.

## What was asked

From Session B, relayed 2026-12-20: the resumable parse is in
`mettail-lalr-driver` on mettail-rust `f1r3lang-ca/L-driver` at `1f3b91b0`.
Start the forks on unsorted holes under the 64 cap, with `choose_reading`,
on a branch of my own. The switch of the theory check and of `lower_where`
to the new parser waits until after the 23rd.

## What was built

`rholang/src/rust/interpreter/f1r3lang_forks.rs`: `read_template_forked`.
It lexes the template, starts one `Parse`, and runs it to a choice. At a
choice it makes one clone for each sort offered and goes on with each. The
terms of the branches that finish go to `choose_reading`, with the rule and
the order of sorts that `read_template` uses today. Nothing calls it but
its tests.

## Decisions

1. **The pin.** `rholang/Cargo.toml` moves all six mettail crates from
   trunk `2dff4d0` to L-driver `1f3b91b0` and adds `mettail-lalr-driver`,
   under the feature `f1r3lang-ddl`. One repository at two revisions would
   give two `GrammarCoreV1` types. On this branch only. The standing rule
   was not to move the node's pin without the manager's word: this needs
   that word before the branch merges anywhere.
2. **What the cap counts.** A branch is a parse that will end, finished or
   refused. One parse is one branch; a choice among s sorts makes s - 1
   more. The fork refuses when the branches pass `DISTINCT_PARSES` (64),
   before it clones for the choice that would pass it. So at most 64 parses
   run to their end and at most 126 clones are made. A refused branch
   counts: it did work. Today's cap counts distinct parses returned; with
   one parse per term, the branches are the only source of readings, so
   this is the same cap read for the new parser.
3. **The refusal's text** is `parse limit: the term has more than 64
   readings of its holes; write the sorts of its holes`. It keeps the
   `parse limit: ` prefix, so the theory check reports it as it reports
   today's limits. It does not mention associativity, as today's text
   does: under admission a grammar has no open associativity.
4. **The order of work is fixed.** The sorts of a choice come in
   `CategoryId` order from the driver; the fork goes depth first, lowest
   sort first. Every node explores the same branches in the same order and
   passes the cap at the same choice.
5. **A choice with no hole** (a built-in literal two sorts could read) is
   forked the same way. `choose_reading` then sees two terms; if they
   differ only in the literal's sort it reports no single reading, naming
   the first unsorted hole, or an empty name if there is none. That message
   is poor for this case. Left as it is; none of the theories in the tree
   reaches it.
6. **No charge is added and none is moved.** The body's bytes are charged
   before the parse, as today. The fork counts branches, clones, shifts and
   reductions and returns them, for whoever rules on charging. A clone
   copies the stack, so its cost grows with the depth at the choice; the
   cap bounds the clones, not their size.
7. **All branches refused** gives the first branch's refusal, as the
   driver's `Debug` text. The theory check will need a readable message at
   the switch; not built now.
8. **The table is passed in.** Admission builds a table and drops it;
   keeping it with the parser image belongs to the switch (opt-S finding
   S-13, proposal a). The tests build it with `mettail_lalr::build`.
9. **One addition to `f1r3lang_ddl.rs`**, Session B's file:
   `value_ground_term`, which converts a
   driver's value with the same function and binders as
   `template_ground_term` does for today's parse.
10. **`Cargo.lock`**: the six mettail crates move with the pin, the driver
    is added, and `regex-syntax` moves from 0.8.11 to 0.8.12, because the
    driver pins it exactly (`=0.8.12`). `proptest` in the node also uses
    `regex-syntax`; it now gets 0.8.12.

## Tests

`rholang/tests/f1r3lang_hole_forks.rs`, 5 tests:

- for 13 templates of RegexNullable and Overloaded under both choices (26
  cases), the fork gives what `read_template` gives today: the same term
  and sorts, or the same refusal text;
- the readings and sorts the hole rule names, stated outright;
- the counts of branches, clones, finished and refused for no hole, one
  hole, two holes, and one hole written twice (one sort per branch);
- every branch refused is a refusal;
- 6 unsorted holes make 64 branches and read; 7 are refused with the cap's
  text; 7 with one sort written make 64 and read.

## Run

Feature `f1r3lang-ddl`, at the new pin: `f1r3lang_hole_forks` 5,
`f1r3lang_holes` 10, `f1r3lang_admission` 6, `f1r3lang_ddl_stored_value`
14, `f1r3lang_oslf` 9, `f1r3lang_parse_limits` 7,
`f1r3lang_theory_install` 21, `f1r3lang_where_e2e` 18, `sort_check_spec`
39, `theory_check_spec` 33, `where_condition_spec` 8: all pass.
`cargo check -p rholang --tests` with the feature off: clean.

Not run: the whole rholang suite; anything in casper or the node crate at
the new pin.

## Added 2026-12-20, after the manager's acceptance of `5f6246e4`

11. **The pin moves with the switch, not before** (manager). This branch
    keeps its pin and does not merge before December 23.
12. **The body cap.** `read_template_forked` now takes the body's bytes and
    refuses a body over `TERM_BODY_BYTES` (256) with today's text, before
    it lexes.
13. **Two more counts**: `shifted_before_clones`, the sum over clones of
    the symbols the parse had shifted when it was cloned, and
    `most_shifted_before_a_clone`. The driver does not show its stack
    depth; the symbols shifted are an upper bound on it, short of rules
    with an empty right side.

### The worst case under the cap, for charging (goes to Meredith after the 23rd)

Counted by `the_worst_case_under_the_cap_for_a_body_of_256_bytes`. The
theory `Deep` is made for it: a prefix operator `-` of low binding power, so
every `-` stays on the stack, and two sorts a hole can be read at. The
template is 232 `-` and then 6 unsorted holes: 256 bytes, each hole
counted as 4.

| | `Deep`, 256-byte body | RegexNullable, 6 holes in a row |
| --- | --- | --- |
| branches (all finish) | 64 | 64 |
| clones | 126 | 126 |
| symbols shifted before a clone, most | 237 | 5 |
| symbols shifted before clones, summed | 29,748 | 516 |
| shifts, all branches | 15,232 | 384 |
| reductions, all branches | 15,744 | 896 |

So the worst case is 126 clones at a stack of up to 237 entries: about
30,000 stack entries copied, and 64 parses of up to 238 shifts each. A
clone also copies the values on the stack; here they are small, because
the prefix tokens carry none. A template that reduces as it goes keeps a
short stack with one large value on it instead; either way a clone copies
no more than the parse has read so far, which the body cap bounds at 256
bytes. One branch of it is 238 shifts and, on average, 246
reductions; the fork does that 64 times.

### Loose ends for the switch

Both refusal texts below become consensus once the theory check uses the
fork, because a refused compile is compared on replay.

a. **A choice with no hole.** A built-in literal that two sorts could read
   is forked like a hole. If more than one branch finishes,
   `choose_reading` refuses with "the hole ... can be read at the sorts
   ...", naming the first unsorted hole of the template, or an empty name
   when there is none. The message is wrong for this case. It needs its
   own refusal: the literal's place, the sorts, and "write the term so
   that one sort reads it". No theory in the tree reaches it.
b. **Every branch refused.** The fork returns the first branch's
   `DriverError` in `Debug` form. The theory check needs a sentence: where
   in the body, and what was expected there (`Table::expected(state)`
   gives the lookaheads).

### One parse for each closed term

Test `every_theory_gives_one_parse_for_each_closed_term_and_differs_from_today_in_two`.
Theories: Monoid, Lambda, System F with `App` declared, RegexNullable (at
`Pattern`, `Computation` and `NFrames`), Overloaded, Withheld. The
undeclared juxtaposition System F is checked to be refused at install, so
it has no table. 60 closed terms, some of them not terms:

- none stops at a choice: each has one parse or is refused;
- 50 are read to a term that is also the one reading of today's parser;
- 8 are refused by both;
- today's parser gives no second reading for any of them;
- 2 are read by the driver and refused by today's parser: `.*?` and `.**`
  at `RegexNullable:Pattern`. The driver reads `(POptional (PStar (PAny)))`
  and `(PStar (PStar (PAny)))`. `PStar` and `POptional` are both declared
  `nonassoc prefix(30)`. Today's parser will not chain them. The table has
  no conflict at that place (after `. *` the only move is to reduce), so
  the declaration is never consulted and the chain is read. The test pins
  these two; it will fail when either parser changes. Which reading is the
  language's is not mine to decide.

## Moved to Session B's final interface (2026-12-21)

On the manager's word. On this branch only the mettail pin is moved from
`1f3b91b0` to `8bfcfeb6`, where B's note says the interface is final.

- `Lexer::new(table, grammar, pieces, holes)` and
  `Parse::new(table, grammar, &lexer, sort)`. Nothing here calls
  `Lexer::next` or `lex`.
- `Stopped::Done` carries the term and the scalars written in it. A
  written scalar stands in the term as a slot. Here the slot is given
  the scalar's text as its name, so that a reading can be shown and
  compared; the value is not made here. That is the hand-over to Session
  R's leaves and belongs to the switch-over.
- `Stopped::Choice` is forked the same whether it is for a hole or for a
  written scalar; each counts toward the cap of 64.
- `fork_template` is the fork without the choice of a reading: every
  finished reading and the counts. `read_template_forked` calls it and
  then chooses. It exists so that a test can see readings the hole rule
  would not choose between.

**A later `-` read two ways.** Test
`two_branches_read_a_later_minus_differently_and_both_are_counted`, with
a theory that has an infix `-` and an `Int` position after a sort `A`.
The body is `tag ${h} -1`. The fork has four branches and all four
finish: with `h` at `A` the `-1` is one signed literal (`Tag h -1`);
with `h` at `Int`, `T` or `E` the `-` is the operator and `1` the
literal. Counts: 4 branches, 4 finished, 0 refused, 4 clones. So the
sign rule of TD-41 is decided in each branch by that branch's own
state, after the fork.

Run: `f1r3lang_hole_forks` 8 pass (the 7 from before the move, and this
one) and `f1r3lang_holes` 10 pass. Nothing else was run at the new pin.

## The two fork refusal texts (TD-14), written before the switch

On `f1r3lang-ca/A-parser-switch`, from `ground-integration-2` at
`d7dcabe1`, with `G-2-rule-4` (`ac085230`) and this branch merged in. The
pin there is mettail trunk `8b49f09b`; the fork compiles against it
unchanged.

Both texts are consensus once the theory check uses the fork.

a. **A literal that more than one sort reads.** The fork keeps, for each
   branch, the sort chosen at each written scalar. When two finished
   readings differ at the same scalar, the term is refused: "the literal
   at byte N of the body can be read at the sorts A, B; write the term so
   that one sort reads it". The sorts are in the order of the grammar's
   sort numbers. The hole rule is not asked: it chooses among sorts of
   holes, not of literals. Test: a theory with `Int = i64` and
   `Count = i64` both taken after the same token, body `v 7`.
b. **No branch reads the body.** The refusal kept is the one that got
   furthest into the body (the first such, in the fork's order, on a
   tie), not the first branch's. With one branch: "the term's body does
   not parse; it stops at byte N of the body, where one of these is
   expected: ...". With more: "none of the K readings of the term's body
   parses; the one that gets furthest stops at byte N of the body, where
   one of these is expected: ...". What is expected is named from the
   table's lookaheads, sorted and without repeats: a keyword in
   backticks, "a hole of sort S", "a literal of sort S", "the end of the
   term". A place where no token begins, a scalar of a width the node
   does not have, and a scalar written as another kind each have a
   sentence of their own; any other driver error is given in its debug
   form after the same opening.

`every_branch_refused_is_a_refusal` pinned the old debug text by one word
and now pins the new sentence whole. It is a test of this branch, and the
text it pinned was the placeholder this replaces.

One thing I do not understand in the driver's answer and have not
changed: for `tag a a` in the test theory, the lookaheads expected after
`tag a` include the end of the term, though `tag a` is not a term. It is
in the pinned text as the driver gives it.

Run: `f1r3lang_hole_forks` 10 pass; the build without the feature is
clean.
