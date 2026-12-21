# Session Q: closing table for the triage sheet

Session Q, 2026-12-20. Branch `f1r3lang-ca/opt-Q`, with `f1r3lang-ca/opt-P`
merged at `a079e4c8c`.

"For each COMM" is a plain COMM of W1 unless the row says otherwise. Counter
figures are play only. Allocation figures are play and replay together,
from temporary runs under the `dhat` allocator. All are from a debug build
in the session workspace; none is a time. "Shown" means a test or a trial
on this code gave the result. "Argued" means it is from reading and no test
pins it. No row's class is shown by a test of the change itself, because no
change was built.

This log cites no Glossary anchors. The STE Check and the reference checker
were not run.

| Finding | Count for each COMM | What the change saves | Class | Shown or argued |
| --- | --- | --- | --- | --- |
| [Q-02](Q-02.md) (CA-22). The nesting check deep-clones a term at every level. | At least 110 of 3,018 allocations for a flat term. For a term of depth 48, 30,773 of 73,314 in the deploy. | The clone. In a trial on `Par` alone: 73,314 to 42,544 allocations at depth 48, and linear in depth. | 1 | Class argued. The saving is shown by the trial, which is on no branch. |
| [Q-03](Q-03.md). Each hold decodes the wallet's address again. | 290 allocations: one hold in play, one in replay, 145 each. 183 more for each candidate play refuses. | Most of the 145 for each hold, by carrying the owner beside the bytes. | 1 | Argued. No trial. Remembering the limit instead is probably not class 1. |
| Suspect 2. A guard is decided in the arrival pass and again in the search. | 2 guard decisions for each guarded COMM (W5), one in each; 2n² when n receives and n data share a channel and none is taken. | One decision of the two, where the pass has a verdict. | 1, apart from the starved case | Argued. The order of the charges is from reading; the checker's part is from Session S's note. |
| Suspect 1. A search probes and clones every waiting datum that matches. | 6 datum clones and 2 matcher calls. With n matching data waiting: n probes and n + 5 clones for one COMM (W10). At a join with n data on one channel: n + 2 and n + 11 (W11, where the receive starts the search; the same for a send that starts it, in an off-branch run in two deploys). | n − 1 probes and clones for each COMM on a channel with a backlog. | 1 | Argued. The receive's side is counted on the branch; the send's side is off-branch. |
| [Q-04](Q-04.md) (suspect 9). Charges and their locks. | 19 charges; 65 of 84 locks; 3.4 locks for each charge. Guarded COMM: 21 charges. A send that waits: 4. | Up to two of the three locks of each charge that is batched. How many of the 19 can be batched is not counted. | 1 only under the three conditions in Q-04 | Argued. The lock split is from an off-branch run. Dropping zero charges is class 2 and not proposed. |
| Suspect 4. One term is walked and cloned many times. | 6 datum clones, 2 continuation clones, 3,620 bytes to Blake2b. | Not counted apart from Q-02. `encoded_len` walks have no counter. | 1 | Argued. |
| [Q-05](Q-05.md) (suspect 6). A send reads the joins twice. | 5 store reads; 2 for a send that waits; 6 for a send that finds a join of two channels (off-branch). | One read for each send: 2 of the 5. | 1 if nothing can change between the two reads; open otherwise | Argued, and the open case needs an argument that is not made. |
| Suspect 5. Replay's guard walk loads data it does not use. | None. The harness reads the counters in play only. | The data of a join group with no charged guard, for each send in replay. The walk itself is never skipped. | 1 | Argued. |
| [Q-06](Q-06.md) (suspect 7). A new channel reads history twice. | 2 history reads for each new channel, each for a name with nothing in history. | The hashing for one read in two. No read. | 1 | Argued. Small. |
| Suspect 10. Metrics, clocks and spans. | None, by ruling. | Unknown until the flame graph. Q-00 lists the symbols. | 1 | Argued. |
| Suspect 8. A put or a removal moves the whole list. | None. No counter. | Unknown. Lowest of the ten; matters only for thousands of data on one channel. | 1 if order and indices are kept | Argued. |
| [Q-01](Q-01.md). A persistent datum taken by two binds is decided by the search and never priced. | Not a count. | Nothing: it is a question of what is charged. | 2 | The two rules are shown by Session P's unit tests. Which rule changes needs a ruling. |

## Closed, with no proposal

- Suspect 3: Session S's (suspect 6 of S-00).
- Suspect 7 part (b): not class 1 by ruling.
- Suspect 9 part (c), no charge of amount zero: class 2 by ruling.
- Skipping the guard walk on replay: never, by ruling.

## What can still change a number

- W11 run in two deploys, so that the join waits before the send
  arrives. It would put the send's side of suspect 1 and the second fetch
  of suspect 6 on the branch. As it is, W11's receive arrives last.
- Session S's answer on when a wallet's committed amount changes (Q-03).
- A release build and the timing runs. Every figure here is a count.
