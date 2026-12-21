# Session S: ten suspects, ranked (first report)

Base: `f1r3lang-ca/integration` at `6b5996f4`. Everything here is from
reading. Nothing was run, no counter exists yet, and no number below is a
measurement. Each suspect names the counter it needs from Session P. A
suspect becomes a finding file `S-nn.md` when it has a count.

Ranked by how much work I expect it to remove on a workload that uses
where-conditions, then theories, then plain deploys.

## 1. The checker's engine converts between two term forms on every rule attempt

Where: `rholang/src/rust/interpreter/f1r3lang_oslf.rs`,
`NodeEngine::match_term`, `NodeEngine::substitute`,
`NodeSchedule::substitution`.

Read: the checker (`mettail-oslf-image`, `check.rs`) holds terms as `Term`.
Each `match_term` call substitutes into the pattern, renumbers wildcards,
turns the pattern into a `GroundTerm` and then into a reflected `Par`
pattern (`reflect_flt_pattern`), turns the subject into a `Par`
(`reflect_term`), runs the spatial matcher, and reads each binding back from
`Par` to `Term` (`stored_term`). The subject is converted again for every
rule tried on it. `substitute` reflects the template and every binding,
substitutes, and reads the reduct back. `NodeSchedule::substitution` then
reflects the same reduct once more to take its encoded length as the price.

Change: reflect a rule's left side once per image, and a subject once per
position. Price a reduct from the `Par` already built.
Class 1 if the step counts and prices come out the same; the matcher's step
count is charged, so that must be shown.
Counter: conversions `Term -> Par` and `Par -> Term` per guard decision, and
bytes converted.

## 2. A step of the term tries every rule at every reactive position

Where: `mettail-rust` `oslf-image/src/check.rs`, `Run::tau`, `Run::matched`,
`Run::step_limit`, `Run::reactive_positions`.

Read: `tau` loops over every reactive position and, inside, over every rule
of the image, with no index by head constructor. Each attempt clones the
rule's left side. Each attempt calls `step_limit`, which finds the affordable
step count by doubling to 2^62 and then bisecting: on the order of 120 calls
to `match_steps` per attempt when the budget is large. `tau` rescans the
rules for withheld ones on every call. `reactive_positions` scans the
reactive table linearly at every node. `replace_at` rebuilds the term around
each reduct.

Change: index rules by head constructor; compute the step limit once per
budget change in closed form; keep the withheld flag in the image.
Class 1 only if failed attempts cost nothing today. If a failed match
against a rule with another head is charged matcher steps, skipping it
changes the charge: class 2. This is the first thing to count.
Counter: match attempts per decision, split matched / failed at the head /
failed deeper; `match_steps` calls; steps charged on failed attempts.

## 3. A deploy's source is compiled three to five times per node per block

Where: `casper/src/rust/v6/executor.rs`, `gate_inputs`, `gate_term`,
`classify_envelope`; callers `inclusion.rs` `GateScreen::refused`,
`executor.rs` execute (line 626), replay (713), `void_before_runs` (966);
then the runtime's own compile in `interpreter.rs`.

Read: a proposer classifies each candidate at the inclusion screen and again
at execute, and the runtime then compiles it to run it. A validator
classifies in `void_before_runs`, again at replay, and compiles to replay.
Classification is a full parse and normalization with nothing kept. For a
deploy with terms each classification compiles twice: the ordinary compile
runs until it meets the first typed channel or term and fails, then the
skeleton compile starts over. `DeltaEstimate::of_source` walks the result
again.

Change: keep the classification with the deploy for the life of the block
(keyed by the deploy's signature); decide "has terms" before compiling, so
the failed compile is not run.
Class 1.
Counter: compiles per deploy signature per block, by caller.

## 4. The logic image of a theory is generated twice per process, and its value decoded four times

Where: `compiler/theory_check.rs` `logic_images()` and `f1r3lang_oslf.rs`
`IMAGES`: two separate process-wide `LogicImages`. Also
`theory_check.rs` `sort_order` and `ParserImageCache`.

Read: the compile step lowers a where-condition against one cache; the
commit site decides it against the other. Each builds the image with
`generate` from the stored canonical bytes. The parser image decodes the
same bytes (`stored_theory_image`), and `sort_order` decodes them again,
though `TheoryLogic` already holds a `SortOrder`.

Change: one cache for both sites; take the sort order from the logic image
or build it with the parser image.
Class 1.
Counter: `generate` calls and canonical-value decodes per theory hash.

## 5. Install elaborates and throws the result away; replay elaborates again

Where: `f1r3lang_ddl.rs`, `perform_theory_install`, `elaborate_for_install`,
`recorded_install_agrees`, `agrees`, `stored_theory_image`.

Read: on play the source is elaborated, and only the hash and canonical
bytes are kept. The parser image is compiled later, at the first term that
names the theory, by decoding those bytes. On replay every install is
elaborated again in full and compared with the record by hash and then by
all the canonical bytes. The record of an accepted install carries the
canonical bytes, which the store also holds.

Change, class 1: put the elaborated language into the image cache at
install, so the first use does not decode and compile.
Proposal, class 3: record the hash only; the bytes are in the store and the
hash is their fingerprint.
Proposal for Meredith, not class 1: replay that trusts the recorded hash
without elaborating is a change to what replay verifies.
Counter: elaborations per install on play and on replay; bytes of install
records per block.

## 6. Every guard decision and every term copies the theory's whole stored value before looking in the cache

Where: `f1r3lang_oslf.rs` `LogicImages::logic_by_hash` ->
`f1r3lang_theory_store.rs` `stored_theory`; `f1r3lang_ddl.rs`
`ParserImageCache::image_by_name` -> `lookup_theory`;
`theory_check.rs` `sort_order`, `where_parts`.

Read: `logic_by_hash` reads the value datum and copies its bytes to build a
`StoredTheory`, then looks the hash up in the cache. That is one store read
and one copy of the canonical value per guard decision. At compile, each
term reads the name datum and the value datum for `theory`, again for
`sort_order`, and again for a where-condition.

Change: look in the cache by hash first; resolve name to hash without
reading the value.
Class 1.
Counter: value-datum reads and bytes copied per decision and per term.

## 7. The image caches are built under one lock, never evict, and one of them empties itself

Where: `f1r3lang_ddl.rs` `ParserImageCache::image`; `f1r3lang_oslf.rs`
`LogicImages::logic`, `LogicImages::sorted`, `Formulae::resolve`.

Read: both caches hold their map's mutex while an image is built, so one
theory's first use stops every other theory's lookup. Neither evicts: an
image per theory hash for the life of the process. Their size is not known
to me. The sorted-condition cache copies the written bytes to make its key
on every decision, and clears itself whole at 1,024 entries. `resolve` walks
the condition with `unserved` on every decision, though the answer depends
only on the image and the condition.

Change: build outside the lock; bound the caches by bytes with an eviction
order; keep `unserved` with the sorted condition.
Class 1. The images are node-local, so eviction cannot change a result, only
when work is done.
Counter: image bytes per theory; builds; time-free proxy: lock waits; sorted
cache hits, misses and clears.

## 8. Settlement starts a runtime and takes a second checkpoint for every block, and reads every touched wallet twice to audit itself

Where: `casper/src/rust/v6/settle.rs`, `settle_block`, `held_by_kind`.

Read: `settle_block` spawns a runtime at the mid root, resets it, applies
the charges, and takes a checkpoint: a second root per block after the one
the runs produced. Before and after applying, it sums the holdings of every
touched wallet to check conservation. The touched list is not deduplicated.

Change: settle in the store the runs used and take one checkpoint, if the
mid root is not needed as a stored root. Keep the audit but read each wallet
once.
The single checkpoint is class 1 only if the settled root is unchanged and
nothing reads the mid root; I have not traced who reads it. Treat as a
proposal until that is known.
Counter: runtime spawns and checkpoints per block; wallet reads in the
audit.

## 9. Settlement spends once per charge record, though it already holds one total per wallet

Where: `settle.rs`, `apply`, `charges`.

Read: `charges` builds a record per envelope per payer and also a map of
total debit per wallet. `apply` loops over the records and calls
`stacks.spend` for each, in boxcar steps, then `combine` for each debited
wallet. Production uses `Boxcar::unbounded()`, so one spend per record. A
wallet that pays for many envelopes is read and written once per envelope.

Change: one spend per wallet from the debit map.
Class 3 unless the wallet's stored form after `combine` is the same either
way; that has to be shown from `RevStacks`, which I have not read.
Counter: spends and wallet-cell writes per settlement against distinct
wallets debited.

## 10. The compile step repeats per-theory work for every term

Where: `compiler/theory_check.rs` `parsed`; `compiler/where_check.rs`
`where_guard`; `f1r3lang_oslf.rs` `LogicImages::sorted`.

Read: for each term the check recomputes the theory's rule table (a pass
over all productions) to set the conversion bound, and `read_template`
converts every reading of the term under that bound before choosing one. A
where-condition is sorted against the image at compile, written out, and
then parsed and sorted again from the written bytes at the commit site.

Change: keep the rule table with the image. The second sort is covered by a
cache that suspect 7 would make reliable.
Class 1.
Counter: rule-table passes per term; readings converted per term.

## Suspects from the brief

| suspect | status |
|---|---|
| replay re-elaborates every install and compares hashes | confirmed by reading (5); it also compares all the bytes |
| the logic image is a node-local cache | confirmed (4, 7): two caches, built at first use, never evicted; size unknown |
| cost of an explored step in the checker | (1) and (2); not counted yet |
| the gate classifies from a skeleton on every admission | confirmed (3), and twice per classification for deploys with terms |
| settlement work per record | confirmed (8, 9) |

Not studied, as instructed: the old term parser.

## Status after the second report (2026-12-20)

- Suspects 1, 2 and 3 have finding files: [S-01](S-01.md), [S-02](S-02.md),
  [S-03](S-03.md). 1 and 2 are counted by a test; 3 is counted by reading.
- Suspect 2: a failed match is charged, so the head index is class 2.
- Suspect 5, third part (replay trusting the record without elaborating) is
  closed: Meredith ruled on 2026-12-14 that replay re-elaborates and
  compares. It is not proposed.
- Suspects 8 and 9 have their classes: [S-08](S-08.md), [S-09](S-09.md).

## Status after the sixth report (2026-12-20)

- Suspects 4 to 7 have finding files: [S-04](S-04.md), [S-05](S-05.md),
  [S-06](S-06.md), [S-07](S-07.md). Suspect 4 is confirmed but is work done
  once per theory per process; it ranks last of the ten.
- Suspect 3 is counted at the casper level (workload S-BLOCK).
- A new finding outside the ten: [S-11](S-11.md).
- Suspect 10 has no file yet.
