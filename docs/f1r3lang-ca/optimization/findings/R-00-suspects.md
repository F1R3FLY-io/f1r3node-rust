# Session R: ten suspects, ranked (first report)

Layer: the f1r3lang data path, from a term in source to its stored form and
back. Base `f1r3lang-ca/integration` at `a35e022c` (after `6b5996f4`), with
`f1r3lang-ca/opt-P` at `5f5a4804` merged. Branch `f1r3lang-ca/opt-R`.
mettail-rust read at `48b1f0d`.

This file cites no Glossary anchors. The STE Check and the reference checker
were not run.

## How the numbers were taken

All counts are from `rholang/tests/f1r3lang_opt_r_sizes.rs`, run with
`--features f1r3lang-ddl,shared/perf-counters`, one test thread. Bytes are
`prost` encoded lengths, which is what `storage_cost_produce` charges.
Allocations are counted by a counting allocator in that test file, through
Session P's `AllocCount` and `AllocBytes`. It is a debug build: allocation
counts are a property of the code and do not depend on the profile, except
where the optimizer removes an allocation outright. No times are reported.

The proposed encodings were built inside the test, as values, only to take
their length. Nothing in the node produces or reads them.

The rows as printed are in `R-00-measurements.txt`. Two runs gave the same
rows.

## Stored bytes of a term, present and proposed

Present: `EList[tag, marker, children..]`, tag and marker each a `GPrivate`
whose id is `mettail.term.f1r3lang-theory:<64 hex>.<label>` (96 bytes plus
the label).

Proposed, four variants, each measured:

- A, hashed tag: each tag is a 32-byte `GPrivate` (the hash of today's
  name); the marker is a boolean. Every node still names its theory.
- B, root and label: the theory's 32-byte hash once, at the root; each tag
  is the constructor's label alone; the marker is a boolean.
- C, root and index: as B, with the tag an integer, the constructor's
  position in the installed grammar.
- D, packed: the theory's hash at the root and one byte array, the
  constructors in pre-order as integers. No list per node, no marker.

| theory | body | constructors | reserved leaves | present | A | B | C | D |
|---|---|---|---|---|---|---|---|---|
| Monoid | `1` | 1 | 0 | 222 | 51 | 69 | 64 | 53 |
| Monoid | `(1*1)` | 3 | 0 | 673 | 159 | 118 | 102 | 55 |
| Monoid | 3 products | 7 | 0 | 1,575 | 377 | 221 | 182 | 59 |
| Monoid | 15 products | 31 | 0 | 6,987 | 1,685 | 845 | 674 | 83 |
| Monoid | 63 products (253 bytes) | 127 | 0 | 28,718 | 6,917 | 3,341 | 2,642 | 183 |
| System F | `k` | 1 | 0 | 220 | 51 | 67 | 64 | 53 |
| System F | `k y` | 3 | 0 | 668 | 159 | 113 | 102 | 55 |
| System F | `(lam x.x)` | 1 | 2 | 475 | 147 | 131 | 90 | 55 |
| System F | `(lam x. x) y` | 3 | 2 | 923 | 256 | 179 | 128 | 57 |
| System F | `(lam x. (lam z. (x z))) (lam w. w)` | 5 | 6 | 1,881 | 559 | 359 | 223 | 63 |
| System F | 8 nested `lam` (65 bytes) | 8 | 9 | 2,932 | 868 | 531 | 331 | 69 |
| Regex | `.` | 1 | 0 | 223 | 51 | 70 | 64 | 53 |
| Regex | `()*` | 2 | 0 | 454 | 104 | 100 | 83 | 54 |
| Regex | `nEval(.,nNil)` | 3 | 0 | 676 | 159 | 121 | 102 | 55 |
| Regex | `nEval(.\|()*,nNil)` | 6 | 0 | 1,359 | 321 | 206 | 161 | 58 |
| Regex | `nEval` with 4 `nAltLeft` frames | 11 | 0 | 2,516 | 595 | 367 | 264 | 63 |
| Regex | `nEval` with 16 `nAltLeft` frames (221 bytes) | 35 | 0 | 8,036 | 1,903 | 1,099 | 756 | 87 |

Present bytes for each constructor: 222 to 229 without binders (the brief's
226 is confirmed), 307 to 475 in System F terms with binders, because each
binder leaf and each bound-variable leaf is a list of its own with a tag of
about 110 bytes. Of Monoid's 28,718 bytes, 25,336 are the ids of 254
`GPrivate` names, and those 254 names have 3 distinct values.

In C and D my test gives every reserved leaf one index, so a bound variable
loses its number. The System F figures for C and D are low by about one
byte for each bound variable.

## The ten, ranked

Ranked by bytes or work removed on a workload that sends, stores and
matches terms. Each has its own file.

| # | Suspect | Verdict | Class | File |
|---|---|---|---|---|
| 1 | The theory-qualified tag in every node | confirmed, measured | 3 | R-01 |
| 2 | The ground marker is a second 100-byte name in every node | confirmed, measured | 3 | R-02 |
| 3 | A node above a hole carries a 334-byte marker expression | confirmed, measured | 3 and 2 | R-03 |
| 4 | A binder leaf and a bound-variable leaf are tagged lists | confirmed, measured | 3 | R-04 |
| 5 | The term as a tree of `Par`: 6 allocations and 1,749 bytes of memory for each constructor at every copy | confirmed, measured | 3 | R-05 |
| 6 | Reflection formats, encodes and wraps the same tag for every node | confirmed, measured | 1 | R-06 |
| 7 | Read-back rebuilds the marker names at every node; nothing charges it | confirmed, measured | 1, with a class 2 option | R-07 |
| 8 | Rewriting a term with holes copies each subtree once for each level above it | confirmed, measured | 1 | R-08 |
| 9 | Each conversion rebuilds the theory's label table; every reading is converted | confirmed, part measured | 1 | R-09 |
| 10 | A guard-charge record is 36 to 39 bytes, 34 of them a hash the event often already holds | confirmed, measured | 3 | R-10 |

Added 2026-12-20, not optimizations: R-11 (a stored term with a binder has
no read-back) and R-12 (a binder inside a rho pattern hides a typed
channel). Run-time measurements were added to R-03 and R-05, and the study
of variants B and C to R-01.
R-13 (run-time allocations quadratic in a term's depth, for Session Q) and
R-14 (the where-guard's encoding) followed.
R-15 (two sources that make the parser panic, and what the node does with
them) is a functional gap found by Session S.

## The brief's suspects, one by one

- "About 226 bytes per constructor": confirmed. R-01, R-02.
- "That tag is repeated in every node": confirmed. R-01.
- "A theory is looked up and its image rebuilt on each use": half
  dismissed. The image is built once for each stored hash for the life of
  the process (`ParserImageCache`, keyed by hash, never emptied). The
  lookup that comes before the cache is Session S's suspect 6 and I do not
  repeat it. What I can add is the size of one build, below.
- "Per-term conversion work and the checker's read-back are uncharged":
  confirmed by reading. The only compile-time charge on a term is
  `parsing_cost` on its body's bytes. Conversion is bounded by an allowance
  and not charged. Read-back in `Formulae::resolve` runs before any charge
  and an unresolved guard costs 0. Sizes in R-07 and R-09.
- "The encoding of guard-charge records": R-10.

## Measured, and passed to other sessions

- **The parser, for Sessions B and D.** Parsing a body with the present
  parser (`parse_term_template`) allocates 535 times (85 KB) for Monoid
  `1`, 1,794 times for System F `k`, 3,020 times for Regex `.`, and about
  258 times and 49 KB more for each constructor: 32,803 allocations and
  6.2 MB for a 253-byte Monoid body, which is charged 253 phlo. Converting
  the parse to a `GroundTerm` is 10 to 233 allocations. The parser is
  being replaced, so this is a baseline for the LALR(1) parser, not a
  finding of mine.
- **The size of a theory's images, for Session S (suspects 4 and 5).**

  | theory | source | canonical value | parser image build | logic image build |
  |---|---|---|---|---|
  | Monoid | 268 | 1,210 | 27,016 allocations, 11.9 MB | 273 allocations, 45 KB |
  | System F | 280 | 1,208 | 35,725 allocations, 13.1 MB | 317 allocations, 48 KB |
  | RegexNullable | 3,583 | 11,686 | 72,036 allocations, 17.9 MB | 4,765 allocations, 581 KB |

  The parser image is built while `ParserImageCache`'s one mutex is held,
  so every other compile in the process that needs any theory waits for
  it. `theory_tag_label` allocates 33 times to make an 80-byte string and
  is called once for each guard decision (`Formulae::resolve`).
- **Session S's suspect 1** (the checker's engine converts between two
  term forms on every rule attempt) is priced by R-06 and R-07: each
  `Term -> Par` is 12.6 allocations and 2,963 bytes for each constructor,
  each `Par -> Term` is 7.5 allocations and 684 bytes.
