# canary-sync: merging ca-canary into the f1r3lang-on-CA line

Branch `f1r3lang-ca/canary-sync` merges `ca-canary` into
`f1r3lang-ca/integration`. See the [CI guide](../../ci.md) for the canary
queue. The glossary anchors are in [Glossary](../../Glossary.md).

## What the canary changed that touches our work

The canary touched none of the guard, seal, meter, replay or settlement
files. Its event protos stop at field 7 (`ProduceEventProto`) and field 3
(`ConsumeEventProto`), so the `guardCharges` fields (8 and 4) do not
collide. One adaptation was needed: the canary's new test
`rspace++/tests/cold_gc_retention_memory_spec.rs` builds an `event::Produce`
and so needed `guard_charges: vec![]`.

## The v6 pre-state-hash rule

At integration `d68aad6`, `v6/validity.rs` `check_structure` required
`pre_state_hash == attestation.root`, and `v6/engine.rs:913` wrote
`attestation.root`. The canary changed both in `b7e257b5d` ("remove the
duplicate pre-state hash from protocol 7 blocks"): a v6 block must carry an
empty pre-state hash, and construction writes `Bytes::new()`. Integration
had not touched those lines after the merge base, so the three-way merge
took the canary's change on both the validity path and the construction
path. Nothing was dropped.

The merged tree therefore follows the canary's convention on every v6 path:

- Validity: `pre_state_hash` empty, `post_state_hash == attestation.root`.
- Construction: `pre_state_hash: Bytes::new()` (`v6/engine.rs`, `v6/backend.rs`).

Consequence: a v6 block from an integration node (`d68aad6`) and one from a
canary-sync node refuse each other on the pre-state rule. The soak
candidate must be the canary merge, not integration.

This rule is for v6 blocks only (the `body.v6` extension). The legacy block
path still chains each block's pre-state to the prior post-state.

## Tests of ours and the empty v6 pre-state

Every guard, seal and replay test of ours runs at the interpreter and
runtime level and inspects runtime roots (`create_checkpoint().root`), not
v6 block pre-state hashes; none assumes `pre == root`.

`casper/tests/batch1/f1r3lang_end_to_end_spec.rs:134` asserts
`block2.pre == block1.post`. That is the legacy chained-state path
(`TestNode`, `BlockMessage`, `propagate_block_at_index`), where the
pre-state is the prior post-state and the replay starts from it
(`replays_to_its_post_state`, line 62). It is unaffected by the v6 rule and
passes.

## one_envelope_profile

`v6::exit_spec::one_envelope_profile` is an `#[ignore]`d measurement test
that profiles where one envelope's run time goes. It panics with
`RootNotFound` at `spawn_runtime(&pre)`. Meredith's runs attribute the
failure to `ca-canary` alone, not to the merge. It is outside the required
test set (it ran only under `--include-ignored`) and touches none of our
work. Closed.

## Test results on canary-sync

Verified by running (stable toolchain):

- `cargo check --workspace --tests`, feature off and on: both pass.
- rholang suite feature off: 2761 passed, 0 failed; feature on: 2851
  passed, 0 failed.
- casper v6 + merging (feature on): 209 passed; the only failure is the
  ignored `one_envelope_profile` above.
- Session B's six settlement tests (`913e46c`), on a throwaway merge: pass.
- Session A's `a_where_guard_plays_and_replays_to_the_same_settlement`:
  passes.
- casper f1r3lang end-to-end + theory-install: 6 passed.
- `cargo clippy -p rho-pure-eval --lib`: clean.

## Landed in integration

Merged into `f1r3lang-ca/integration` as a merge commit (no squash, no
force) at `b2eb7d7b`, parents integration `3211ffd4` and canary-sync
`031dc45d`. From this commit on, integration follows the canary's pre-state
rule: a v6 block carries an empty pre-state hash and `post_state_hash ==
attestation.root`. A node built from integration before `b2eb7d7b` and one
built from it afterward refuse each other's v6 blocks, so the soak and all
nodes must move to `b2eb7d7b` or later together.

Open branches that build, validate, or test a v6 block must re-merge
integration at `b2eb7d7b` before they produce or check blocks against a
synced node. A branch that is purely interpreter-level needs nothing.

Step 4 at `031dc45d` (integration `3211ffd4` absorbed), all green:

- `cargo check --workspace --tests`, feature on: pass (feature off checked
  at the prior canary-sync tip).
- rholang suite feature off: 2770 passed, 0 failed, 71 ignored.
- rholang suite feature on: 2895 passed, 0 failed, 71 ignored.
- casper v6 + merging + f1r3lang end-to-end (feature, default filter):
  203 passed, 0 failed, 12 ignored; all six settlement tests, the five
  end-to-end tests, and the region where-guard test pass. The ignored
  `one_envelope_profile` measurement test is excluded by the default
  filter; it fails on ca-canary alone, is closed, and touches none of this.
