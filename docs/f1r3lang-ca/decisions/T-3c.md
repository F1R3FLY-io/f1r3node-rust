# T-3c decisions: install one closed Theory

Branch `f1r3lang-ca/T-3c`, cut from `f1r3lang-ca/integration` at `3b3804d`.
The mettail-rust crates are pinned to `f1r3lang-ca/T-3c` at `90de6e3`.

These decisions are reversible unless the text says "for a ruling".
This log cites no Glossary anchors. The STE Check and the reference checker
were not run.

## 1. The system process

- URN `rho:f1r3lang:theory:install`, fixed channel and body reference 73,
  arity 3: `(name, sourceText, ack)`.
- `name` is a string of 1 to 128 bytes. It must equal the name that the
  Theory text declares.
- `sourceText` is a string, or a byte array that holds UTF-8.
  A Rholang string literal on this line keeps a backslash as written, so it
  cannot hold a double quote. Theory text holds double quotes around every
  terminal. A deploy therefore sends the text as `"<hex>".hexToBytes()`.
- The answer on `ack` is `(true, <32 hash bytes>)` or `(false, "<reason>")`.
  Reasons: `name-invalid`, `source-too-large`, `source-not-utf8`,
  `name-bound`, `elaboration-failed: <diagnostic>`, `name-mismatch`.
- The process exists only when the `f1r3lang-ddl` feature is on. The casper
  crate forwards the feature, and the node feature turns both on.

## 2. Size limit

The source text is at most 65,536 bytes. A text of 65,536 bytes is accepted
and a text of 65,537 bytes is refused before elaboration. The Monoid text is
268 bytes and its canonical value is 1,210 bytes. There is no separate limit
on the size of the canonical value.

## 3. What is stored, and how

Ruling from Meredith, 2026-12-15: the store is in the tuple space and the
writes are real produces with events. They go through the charging space.

Three reserved unforgeable channels. Each is
`GPrivate(Blake2b256(domain ‖ key))`:

- name channel, domain `f1r3fly/f1r3lang/theory-name/v1/`, key the name,
  holds `("f1r3lang-theory-name", hash)`;
- value channel, domain `f1r3fly/f1r3lang/theory-value/v1/`, key the hash,
  holds `("f1r3lang-theory-value", canonical bytes)`;
- claim channel, domain `f1r3fly/f1r3lang/theory-claim/v1/`, key the name,
  holds nothing after an install.

`hash` is BLAKE3-256 of the canonical bytes, the same 32 bytes that the tag
label carries. Each datum has a fixed random state, derived from its domain
and key, so one name or one value gives the same bytes in every block.
Nothing removes a binding or a value.

## 3a. Order of an install

1. Check the name rule, the size limit and UTF-8. No charge.
2. Check that the name is unbound. No charge.
3. Charge `parsing_cost` on the source text.
4. Elaborate.
5. Check that the declared name equals the name argument.
6. Claim: place a linear consume with a fixed continuation on the claim
   channel, then produce a fixed token there. The two COMM.
7. Produce the value datum, if the value channel is empty.
8. Produce the name datum.

Storage for steps 6 to 8 is charged by the charging space under its existing
rules. The install adds no storage charge of its own.
An install that is refused in steps 1 to 5 performs no event.
A process-wide lock covers steps 2 to 8, so of two installs of one name in one
deploy the second is refused at step 2.

## 3b. Conflict at merge

Two sends on one channel from parallel blocks do not conflict
(`rspace++/src/rspace/merger/merging_logic.rs`, `conflicts`). The claim does.
The claim consume and the claim token are the same events in every block that
claims one name, so rule 1 (the same linear event destroyed by a COMM in both
branches) fires on the claim channel. Different names have different claim
channels. No merge rule was added.

A comment in the merge code says that events in a log are unique. The claim
events are equal on purpose. The test
`identical_claims_in_sibling_blocks_are_a_rule_one_conflict_and_each_block_replays`
shows that the index holds one claim per block, that the conflict reason is
`racesForSameIOEvent: consumeRaces=1, produceRaces=1` on the claim channel
only, that each block replays, and that the surviving block replays after the
merge.

## 3c. The value channel after a merge

The declared name is part of the canonical value: the test
`the_declared_name_is_part_of_the_canonical_value` shows that the same body
under another Theory name has another hash. With the rule that the name
argument equals the declared name, one value implies one name. Two parallel
installs of one value therefore claim one name and conflict, and the merge
keeps one of them. Two installs that do not conflict have different names,
different values and different value channels. In one line of descent the
second install is refused before it writes.
`ChannelChange::combine` also keeps one copy of byte-identical data from
sibling blocks, but no accepted merge now depends on that.

## 4. Lookup

`f1r3lang_theory_store::lookup_theory(store: &dyn CellStore, name: &str)
-> Result<Option<StoredTheory>, TheoryStoreError>`.
The module compiles with the feature on or off and uses no mettail crate.
A caller that holds a hot store passes `&HotStoreCells(hot_store)`.
A lookup reads the hot store and logs no event. Ruling: a lookup that finds
nothing in parallel with an install is the serial order lookup then install,
and a binding does not change once made.

## 5. Play and replay

Ruling from Meredith, 2026-12-15: validators do not trust the proposer's
elaboration. Replay elaborates the source text again.

The process is in `non_deterministic_ops`, so its output is recorded with the
produce event and given back on replay. An accepted install records the
response and the canonical bytes. Only the response is sent on `ack`.

Replay runs the same steps as play, with the same charge. It recovers the
source text from the deploy: the replayed call carries the same arguments.
At each step it requires that its own result is the recorded result:

- a refusal must have the recorded reason, including the diagnostic text of
  an elaboration failure;
- an acceptance must have the recorded hash and the recorded bytes.

Then it performs the same claim and the same produces, which the replay space
checks against the block's log.
A recorded `name-bound` is sent again without a check. Two installs of one
name in one deploy can run in another order on replay, so the replaying node
cannot tell which of them was second.
Any disagreement fails the deploy on the replaying node.

Every read of an installed theory (`lookup_theory`, `ParserImageCache`) uses
the stored value and never the source text.

## 5a. Feature gate

Ruling: a node without `f1r3lang-ddl` cannot validate an install. Every node
of a shard on the new protocol version is built with the feature. The
elaborator is pinned by the shard-wide protocol version, so validators on one
version agree. Nothing in the code enforces this yet: no protocol version is
read, and the feature is off by default.

## 6. Parser images

`ParserImageCache` is an in-memory map from hash to parser image. It is not
state. `image_by_name` reads the stored value, decodes it, rebuilds the
grammar with `value_to_core`, and compiles the image when the hash is not in
the cache. The install process does not build an image. No runtime owns a
cache yet; the tranche that parses terms must create one.

## 6a. Constructs the text frontend does not read

Ruling from Meredith, 2026-12-15: nothing is added to the text frontend of
mettail-elab before December 23.

When elaboration fails, the reason on `ack` is
`elaboration-failed: <construct> (<line>:<column>); <frontend diagnostic>`
for three constructs, and `elaboration-failed: <frontend diagnostic>`
otherwise. The frontend diagnostic is passed through unchanged.

| Construct | Reason text |
| --- | --- |
| `token X ::= [class];` | token declarations by regular expression are not supported |
| `if intrinsic f(..) => (..) then` | rewrites with an intrinsic premise are not supported |
| `Options { .. }` | the Options section is not supported |

The install does not parse the text a second time. It takes the first
position in the frontend diagnostic and looks at that one source line: a line
that starts with `token` and holds `[`, or a line that holds the word
`intrinsic`. For `Options` it uses the diagnostic itself, which names the
identifier. A failure on such a line for another cause gets the same label.

The `Options` section is refused, not skipped: the frontend at `90de6e3`
reports `expected }, found identifier Options`. A theory with limits does not
install as though they applied.

## 7. Open

1. The charge tests named in the manager's message of 2026-12-15 12:10 are in
   a block of 11:46 that this session did not receive. The parsing charge is
   built from the one-line summary. No test here measures a charge.
2. An install that runs out of phlogiston at the parsing charge returns the
   error from inside a recorded process. The dispatcher wraps such an error
   as a failed non-deterministic call. No test here covers that path.
3. A recorded `name-bound` refusal is not checked on replay (section 5).
4. Replay compares the text of an elaboration failure. A change to a
   diagnostic message is therefore a protocol change.
5. Who may install. Any deploy may install, and a name once bound is bound
   for the life of the shard.
6. The process-wide lock serializes every install in the process, across
   runtimes.
