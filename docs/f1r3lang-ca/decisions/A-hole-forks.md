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
