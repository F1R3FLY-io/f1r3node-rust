# Session R: counts on Session P's workloads

Retaken 2026-12-20 on `f1r3lang-ca/opt-R` with `f1r3lang-ca/opt-P` merged
at `e7048cf7`: the baseline in which COMMs fire, with W9. The first take
(opt-P at `d7e6b6c4`) measured sends and receives that waited, because the
harness under-funded the deployer's wallet; its rows are withdrawn.

```
RUST_MIN_STACK=8388608 cargo test -p rholang \
  --features f1r3lang-ddl,shared/perf-counters \
  --test f1r3lang_opt_r_workloads -- --ignored --nocapture --test-threads=1 baseline
```

`f1r3lang_opt_r_workloads.rs` takes Session P's `opt_workloads.rs` in as a
module under a counting allocator, so `alloc_count` and `alloc_bytes` are
filled. Nothing of P's file is changed. Each figure covers what P's
harness counts for one deploy. I did not compare the other columns with
P's published baseline this time.

Counters of mine: `store_read` (reads of the theory store), `lock_acquire`
(the parser-image cache), `bytes_hashed` (a parser image built from its
stored value), `parse_item` (events read to tell two parses apart),
`term_reflect` (a term or pattern written in its stored form at compile).

## Without terms

| W | size | COMMs | allocations | bytes requested |
|---|---|---|---|---|
| W1 | 1 / 8 / 32 / 64 | 1 / 8 / 32 / 64 | 5,261 / 11,469 / 42,934 / 84,867 | 1.5 / 3.4 / 13.5 / 26.7 MB |
| W2 | 1 / 8 / 32 / 64 | 1 / 8 / 32 / 64 | 3,000 / 17,023 / 65,059 / 129,071 | 0.8 / 5.5 / 21.4 / 42.6 MB |
| W5 | 1 / 8 / 32 / 64 | 1 / 8 / 32 / 64 | 2,722 / 15,006 / 57,077 / 113,149 | 0.7 / 4.5 / 17.8 / 35.5 MB |
| W7 | 1 / 8 / 32 / 64 | 3 / 24 / 96 / 192 | 5,687 / 38,278 / 149,908 / 298,651 | 1.7 / 12.0 / 47.1 / 93.4 MB |
| W8 | 1 / 8 / 32 / 64 | 1 / 1 / 1 / 1 | 2,169 / 3,481 / 7,958 / 13,924 | 0.5 / 1.1 / 2.9 / 5.4 MB |

Linear from size 8: 1,310 allocations and 415 KB for each plain COMM (W1),
2,000 and 660 KB for each sealed COMM (W2), 186 and 77 KB for each datum
that stays (W8). For Session Q.

## With terms

| W | size | COMMs | allocations | bytes requested | store reads | cache locks | parse items | term reflections | guard arrivals |
|---|---|---|---|---|---|---|---|---|---|
| W3 | 1 / 4 / 16 | 2 | 2,800 / 2,802 / 2,801 | 0.9 MB | 2 | | | | |
| W4 | 1 | 1 | 81,281 | 19.8 MB | 10 | 3 | 10 | 2 | |
| W4 | 4 | 4 | 9,714 | 3.3 MB | 34 | 9 | 40 | 8 | |
| W4 | 16 | 16 | 40,910 | 13.8 MB | 130 | 33 | 160 | 32 | |
| W6 | 1 | 1 | 21,923 | 4.1 MB | 14 | 4 | 24 | 2 | 1 |
| W6 | 4 | 4 | 34,071 | 12.1 MB | 56 | 13 | 96 | 8 | 10 |
| W6 | 16 | 16 | 278,238 | 103.1 MB | 314 | 49 | 384 | 32 | 136 |

| W9, 4 pairs | k = 3 | k = 31 | k = 127 |
|---|---|---|---|
| cost | 461 | 1,357 | 4,429 |
| allocations | 40,332 | 74,350 | 425,814 |
| bytes requested | 15.3 MB | 17.4 MB | 107.5 MB |
| parse items | 56 | 504 | 2,040 |
| store reads / cache locks / reflections | 40 / 12 / 8 | 40 / 12 / 8 | 40 / 12 / 8 |

What the rows say:

1. **The image cache works.** `bytes_hashed` appears once for each theory
   in the run (11,686 for the regex theory, 1,210 for Monoid) and never
   again. "Image rebuilt on each use" is dismissed with a count.
2. **Four reads of the theory store for each term at compile**, each a
   copy of the theory's stored value. W4: 2 + 8 for each part. W9: 40 for
   8 terms and 4 channels. Session S's suspect 6, counted.
3. **About one theory-store read for each guard arrival.** W6 at 16: 314 =
   2 + 16 x 10 + 152, against 136 arrivals. Also S's suspect 6.
4. **W4 is linear** now that its COMMs fire: 2,430 allocations a part at
   size 4, 2,560 at 16. My earlier remark that it was not linear came from
   data piling up on one channel in the under-funded run, and is
   withdrawn.
5. **W6 is still quadratic**: 136 arrivals for 16 parts (16 x 17 / 2),
   278,238 allocations, seal phlo 93,432. Session P's ledger has it.
6. **W9 is the first row that shows term size.** For each pair, with the
   one-time image build of 27,000 allocations taken out of k = 3: about
   3,300 allocations at k = 3, 18,600 at k = 31, 106,000 at k = 127. That
   is 600 allocations for each constructor at k = 31 and 840 at k = 127:
   worse than linear in the size of the term. Two causes are already on
   file: the present parser (258 allocations a constructor, to be replaced
   by Sessions B and D) and R-13 (run time, quadratic in depth, Session
   Q). R-06 (reflection, 12.6 a constructor) and R-05 (a copy of the tree,
   6 a constructor) are small beside them.
7. **A term that meets its receive at once is not charged for its size.**
   W9 at k = 127: four terms of 28,718 stored bytes each are sent and
   received for a cost of 4,429 in all, about 8 for each constructor. A
   datum that stays is charged about 2.5 phlo a stored byte (my
   measurement in R-05). So the charge for a term depends on whether a
   receive is waiting, by a factor of about 60 at this size. I did not
   trace the charge; whether that is intended is a question for Session P
   and Meredith.

## What this changes in my findings

- The ladder's gain in bytes (R-01, R-02, R-04) is real for data that
  stay and for continuations that wait. For a term that is consumed at
  once the gain is in work, not in charge, on today's schedule (item 7).
- On W9 the largest costs for each constructor are the parser and R-13,
  neither of them the stored form. The stored form's own share is the
  reflection, the copies and the hashing of 226 bytes a constructor; the
  counts here do not separate them. A counter of bytes hashed for each
  produce and consume, if Session Q has one, would.
