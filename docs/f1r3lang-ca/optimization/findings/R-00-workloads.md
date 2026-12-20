# Session R: counts on Session P's workloads

Branch `f1r3lang-ca/opt-R` with `f1r3lang-ca/opt-P` merged at `d7e6b6c4`.
Run 2026-12-20:

```
RUST_MIN_STACK=8388608 cargo test -p rholang \
  --features f1r3lang-ddl,shared/perf-counters \
  --test f1r3lang_opt_r_workloads -- --ignored --nocapture --test-threads=1 baseline
```

`f1r3lang_opt_r_workloads.rs` is Session P's `opt_workloads.rs` taken in
as a module under a counting allocator, so `alloc_count` and `alloc_bytes`
are filled. Nothing of P's file is changed. Each figure covers play and
replay of one deploy, as P's harness counts it. The produces, consumes,
guard charges, seal phlo and cost are equal to P's baseline in every row.

Counters placed by me: `store_read` (reads of the theory store),
`lock_acquire` (the parser-image cache), `bytes_hashed` (a parser image
built from its stored value), `parse_item` (events read to tell two parses
apart), `term_reflect` (a term or a pattern written in its stored form by
the compile step). The checker's own reflections in `f1r3lang_oslf.rs` are
not counted: that file is not mine.

## The workloads without terms

| W | size | allocations | bytes requested |
|---|---|---|---|
| W1 | 1 / 8 / 32 / 64 | 4,909 / 8,966 / 33,071 / 65,173 | 1.3 / 2.4 / 9.5 / 18.7 MB |
| W2 | 1 / 8 / 32 / 64 | 2,417 / 12,890 / 48,731 / 96,484 | 0.6 / 3.8 / 14.8 / 29.3 MB |
| W5 | 1 / 8 / 32 / 64 | 2,360 / 12,434 / 46,899 / 92,822 | 0.6 / 3.5 / 13.8 / 27.3 MB |
| W7 | 1 / 8 / 32 / 64 | 4,649 / 30,686 / 119,818 / 238,550 | 1.2 / 8.9 / 34.9 / 69.0 MB |
| W8 | 1 / 8 / 32 / 64 | 1,843 / 3,148 / 7,627 / 13,592 | 0.4 / 0.9 / 2.8 / 5.2 MB |

All linear from size 8 up: about 1,000 allocations and 290 KB for each
plain COMM (W1), 1,500 and 450 KB for each sealed COMM (W2), 190 and 77 KB
for each stored datum (W8). Not my layer; given for Session Q.

## The workloads with terms

| W | size | allocations | bytes requested | store reads | cache locks | parse items | term reflections | bytes hashed |
|---|---|---|---|---|---|---|---|---|
| W3 | 1 | 2,623 | 0.85 MB | 2 | | | | |
| W3 | 4 | 2,637 | 0.85 MB | 2 | | | | |
| W3 | 16 | 2,680 | 0.85 MB | 2 | | | | |
| W4 | 1 | 80,901 | 19.6 MB | 10 | 3 | 10 | 2 | 11,686 |
| W4 | 4 | 10,982 | 2.8 MB | 34 | 9 | 40 | 8 | |
| W4 | 16 | 91,271 | 15.5 MB | 130 | 33 | 160 | 32 | |
| W6 | 1 | 21,522 | 4.0 MB | 14 | 4 | 24 | 2 | |
| W6 | 4 | 60,825 | 21.6 MB | 74 | 13 | 96 | 8 | |
| W6 | 16 | 839,407 | 303.5 MB | 674 | 49 | 384 | 32 | |

What the rows say, for my layer:

1. **The image cache works.** `bytes_hashed` is 11,686 once, at W4 size 1,
   and never again: the parser image is built once in the process. That
   one build is most of W4 size 1's 80,901 allocations. This is the
   brief's "image rebuilt on each use", dismissed with a count.
2. **Each term costs four reads of the theory store at compile**, and each
   read copies the theory's stored value (11,686 bytes here). W4: 2 reads
   for the channel's declaration and 8 for each part, which has two terms
   (130 = 2 + 16 x 8). This is Session S's suspect 6, counted.
3. **Each guard decision reads the theory store twice** (play and replay,
   or twice in one; not split). W6 at 16: 674 = 2 + 16 x 10 + 512, and 512
   is 2 x 256, the 16 x 16 decisions. That is 6 MB of the theory's value
   copied for one deploy. Also S's suspect 6.
4. **The compile-side term work is constant for each term**: 2 reflections
   and 10 parse items for each part of W4 at every size.
5. **W4's allocations are not linear**: 2,745 for each part at size 4 and
   5,704 at size 16, with the same term work. All 16 sends and 16 receives
   are on one typed channel and every pattern matches every datum. For
   Session Q (suspect 1: a search matches every stored datum).
6. **W6 is quadratic**: 839,407 allocations and 303 MB requested at size
   16, 14 times size 4. Seal phlo goes 687, 10,992, 175,872: 16 times.
   The same law as Session P's ledger row R-01.
7. **W3** does not grow with size, as P's notes say: each further install
   is of the same theory. 2,623 allocations is the count of the last
   install in the loop, which I take to be the name-bound refusal, not an
   elaboration. Not checked.

## What this changes in my findings

Nothing is withdrawn. R-06 (reflection) is small on these workloads: 2
reflections of a two-constructor term for each part. The workloads hold
terms of 1 to 3 constructors, so they do not exercise term size at all;
R-01 to R-05 are about term size. **A workload with terms of 30 to 100
constructors is missing from the set**, and without one the timing runs on
Meredith's hosts will show nothing of the stored form. A proposal for
Session P: W9, n sends and n receives of a Monoid or regex term of k
constructors, each pair on its own typed channel, k in 3, 31, 127.
