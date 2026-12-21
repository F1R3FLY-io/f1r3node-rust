# Session S: closing table

Layer: theory install, the generated logic and its checker, admission and
settlement. Base `f1r3lang-ca/integration` at `6b5996f4`; counts at opt-S
with opt-P `e7048cf7`. "Shown" means a run on this branch gave the count.
"Argued" means the count or the class rests on reading. No change in this
table has been built; every saving is what the counts imply, not a
measurement of a built change.

| finding | count now | what the change saves | class | shown or argued |
| --- | --- | --- | --- | --- |
| [S-01](S-01.md) the checker rebuilds the subject for every rule attempt | 194-node subject, 16 steps: 480 attempts, 91,729 subject nodes turned into `Par`. W6 at 16: 4,256 conversions | one conversion per position, not per attempt: 480 to 32 on that case; one pattern build per rule per image: 480 to 19 | 1 | count shown; saving and class argued |
| [S-02](S-02.md) a: the step-limit search | 42 price calls per attempt at a budget of 10^6, 64 at `i64::MAX`, 83 to 98 on W6 (89,528 at 16) | 2 price calls per attempt | 1 for charging; adds a method to `CostSchedule` in `mettail-oslf-image` | count shown; class argued |
| [S-02](S-02.md) b: every rule tried at every position | 403 of 480 attempts fail at another head; they are charged 825 match steps of 598,027 charged | 84 in 100 of the attempts | 2 as written (for Meredith). 1 with a table of steps per rule: 0 or 3 on all 70 pairs of RegexNullable | count shown; the class 1 form shown for one theory only |
| [S-03](S-03.md) a source is compiled 3n + 1 or 5n + 1 times per block per side | S-BLOCK: 16 plain deploys 49, 16 with terms 81, plus 16 or 32 per inclusion screen | 2n + 1 per node for both kinds, and 2n with the system source kept | 1 | count shown; saving and class argued |
| [S-04](S-04.md) the logic image built twice per theory | 2 builds and 4 decodes per theory per process | 1 build and 1 decode, once per theory per process | 1 | argued |
| [S-05](S-05.md) 1: install keeps only bytes | 1 decode and 2 image builds at first use | those, once per theory per process | 1 | argued |
| [S-05](S-05.md) 2: the record carries the value beside its hash | 11,686 bytes for RegexNullable, per install, in the record | those bytes per install, and one comparison of that length per replay | 3 (for Meredith) | argued; rests on the hash committing to the value |
| [S-05](S-05.md) 3: replay trusting the record | | | closed by Meredith's ruling of 2026-12-14 | |
| [S-06](S-06.md) the stored value copied for every decision | W6 at 16: 152 decisions, 152 x 11,686 = 1,776,272 bytes copied | the copy, and a copy of the condition, per decision; the read stays as a presence test | 1 with the presence test kept | decisions shown; copies argued |
| [S-07](S-07.md) image caches build under their lock, never evict | logic image of RegexNullable 27,118 canonical bytes; size in memory not counted | waiting on the lock; memory bound; one walk of the condition per decision | 1 | argued |
| [S-08](S-08.md) settlement's second runtime and root | not counted | folding settlement into the merge removes a recorded root | 3 for the fold (for Meredith); 1 for reusing a runtime; the double read is the audit and is withdrawn | argued |
| [S-09](S-09.md) one spend per charge record | not counted | n reads, rewrites and locks per wallet paying n envelopes become 1 | 1 | argued |
| [S-10](S-10.md) the theory read again for every term | 4 store reads and 2 copies of the value per term | 2 reads and no copy per theory per compile | 1 | argued |
| [S-11](S-11.md) an equal condition on an equal subject decided n(n+3)/2 times | W6 at 16: 152 decisions, 912 rule attempts, 4,256 conversions, 89,528 price calls | 6 rule attempts, 28 conversions, about 590 price calls, every charge still made | 1 | count shown; saving and class argued |
| [S-13](S-13.md) table construction at install | theories of the tree: 34 to 4,688 set unions, at most 73 states and 101 kernel items. Inside the caps: 1,038,224,882 set unions for a 9,911-byte source | a cap on the work, or a propagation that unions only what changed | a ruling for the cap; 1 for the propagation if the table's bytes are unchanged | count shown |

## What the counts say about order

On the workloads there are, two things dominate my layer: the work inside
one where-condition decided (S-01, S-02 a, S-06) and the number of times an
equal one is decided (S-11). S-03 is the only finding that touches every
deploy of every block. S-04, S-05 part 1 and S-07 are once per theory per
process and come last.

## Not done

- No count for S-08, S-09 or S-10: the store counters are placed on Session
  Q's branch, not on this one.
- Parse cost per byte under the LALR(1) parser: the driver has not landed.
- Two notes written for Session Q: [the budget](S-note-budget.md) and
  [the committed amount](S-note-committed.md).
