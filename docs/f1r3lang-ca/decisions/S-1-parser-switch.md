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
