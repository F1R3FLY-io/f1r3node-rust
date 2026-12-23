# T-4-compile-split: the compile stage in parts

Base: `f1r3lang-ca/T-3-reduce-sample` at `d73a82db9`. Session B. Nothing is
fixed. This file cites no Glossary anchors. The STE Check and the reference
checker were not run. No time was taken or kept in the session workspace.

Changed files: `rholang/src/bin/bench_par_scaling.rs`, this file.

## What was built

Under `--stages`, in a build with `f1r3lang-ddl`, the harness compiles by
calling the compiler's own steps one at a time, and `--csv` has 15 more
columns after the lock columns (52 in all):

| columns | what is inside |
|---|---|
| `parse_wall_s`, `parse_cpu_s` | `RholangParser::parse` of the whole source |
| `sort_check_wall_s`, `sort_check_cpu_s` | `sort_check::check_noting`, the pass over the syntax tree before normalize |
| `elaborate_wall_s`, `elaborate_cpu_s` | `elaborate::elaborate` |
| `normalize_wall_s`, `normalize_cpu_s` | `normalize_ann_proc`. Every typed term is read here: theory lookup, parse of its body by the theory's table, conversion to its stored form, and the theory check |
| `par_sort_wall_s`, `par_sort_cpu_s` | `ParSortMatcher::sort_match` |
| `theory_lookup_wall_s`, `theory_lookups` | time and number of calls of the theory lookup (`theory`, `sort_order`, `where_parts`); this time is inside normalize |
| `typed_terms`, `typed_term_bytes` | bodies charged before their parse: typed terms, patterns and where-conditions |
| `parser_table_builds` | parser images first made during this compile |

`compile_wall_s` is still the whole stage. It also holds the read of the
elaboration origin and the parse charge, so it is a little more than the
sum of the five parts.

To take the numbers: `scripts/bench/scaling/run-t2-serial-imac.sh` on this
branch. It already runs `--stages --csv`; the new columns are in its file.

## What could not be split from the harness

The order asks for "typed-term parse + sort check" and "theory check" as
columns of their own. From outside the node they are not separable:

- The typed-term parse (`read_template`) and the conversion and checks
  that follow it (`reflected_pattern`, `holes_name_what_their_sorts_allow`,
  `top_is_a_constructor`) run inside `theory_check::stored_value` and
  `receive_pattern`, which the normalizer calls for each term as it walks
  the tree. The harness can call the normalizer, not the inside of it.
- The context the harness hands in has two hooks, the lookup and the
  charge. That gives the lookups' time and count and the number of terms,
  which are in the columns. It does not give where a term's parse ends.

What the columns do give: `sort_check` on its own; and, since the
`number` cell has no typed term, `normalize(monoid3) - normalize(number)`
at the same width is the whole typed-term work for 2,048 terms, of which
`theory_lookup_wall_s` is the lookup part and the rest is parse,
conversion and check together.

An exact split needs two timers in `theory_check::parsed`, around
`read_template` and around what follows. That is a change in the node; I
did not make it. Say if it is wanted.

## Decisions

1. **The split path is checked against the compiler in every staged
   repetition.** After everything is measured, the source is compiled both
   ways once more and the two terms are compared; if they differ the row
   is not valid ("the split compile and the compiler give different
   terms"). This is outside every timed region.
2. **`preprocess_floats` is not called**: it is not public. A source with
   a float literal without a suffix would compile to a different term and
   fail the check of decision 1. No cell has one.
3. **Lookups are timed by wall clock only.** A CPU reading is two system
   calls, and there are five lookups for each COMM. Compile runs on one
   task, so the two should agree.
4. **A parser-table build is counted as an image the lookup returns that
   no lookup of this process returned before.** The node's own counter
   (`ParserImageCache::builds`) is on a private static. The image cache is
   filled only through the lookup, never dropped, and under `--stages`
   every compile of the process uses the probed lookup, so a new image is
   a build. A where-guard's lookup at reduce time is not probed; it comes
   after the compile that already made the image.
5. **Not split without `f1r3lang-ddl`**: the columns are empty. Checked
   that the binary still compiles without the feature.

## Counts

Debug build, 16 COMMs, 1 thread, `--stages --csv --warmup 0
--repetitions 2`. Equal for play and replay except the builds.

| cell | theory lookups | typed terms | bytes | table builds: first play / all later |
|---|---|---|---|---|
| none x number x distinct | 0 | 0 | 0 | 0 / 0 |
| none x monoid3 x distinct | 80 | 32 | 208 | 1 / 0 |
| behavioral x monoid3 x distinct | 96 | 48 | 3,184 | 1 / 0 |

- **Table builds in the timed region are zero** once one repetition has
  run: the one build is in the first play of the process. With `WARMUP=1`
  or more no timed row has one. Each row carries the count, so the iMac
  file shows it.
- **Five lookups for each COMM** in `none x monoid3 x distinct`: two for
  each typed term (`theory` and `sort_order`) and one for
  `new s : T1Monoid`. By reading, each lookup reads the theory's name cell
  and then its whole stored value from the hot store before it reaches the
  image cache, and the cache and the sort-order table are each one mutex.
  For 1,024 COMMs that is 5,120 reads of the stored theory.
- The `number` cell has no lookup and no typed term, so its compile is
  rholang parse, sort check, elaboration, normalize and sort only.

Counts of the three cells and three more (behavioral x monoid3, scalar x
regex, structural x wide31 on one channel), with and without `--stages`:
COMMs, events, phlo, ledger cells, work phlo and decisions are equal, and
every staged row passed the term check of decision 1.

## What was run and what was only read

Run: the debug build with `f1r3lang-ddl`; the six cells at 16 COMMs with
and without `--stages`; the three `--csv` runs above (52 fields in every
row, no empty time field); `cargo check` of the binary without the
feature.

Not run: a release build; the wrapper on this branch (its flags are not
changed); any kept timed run; unit tests; any other node test; the
pre-push gate; `rustfmt`.

Only read: `compiler.rs`, `theory_check.rs` (context, lookup, `parsed`,
`stored_value`), `sort_check.rs` (`check_noting`, `with_notes`),
`elaborate.rs`, the parser-image cache in `f1r3lang_ddl.rs`,
`lookup_theory`.
