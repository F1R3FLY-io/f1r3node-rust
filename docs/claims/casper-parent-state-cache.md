# Parent identity in the Casper merge cache

```yaml
claim_id: CLAIM-CASPER-PARENT-CACHE-001
artifacts:
  - casper/src/rust/util/rholang/interpreter_util.rs
  - casper/src/rust/util/rholang/runtime_manager.rs
  - scripts/ci/check-tla-invariants.sh
  - scripts/ci/test-check-tla-invariants.sh
status: mechanized
mechanization: formal/rocq/finalized_floor/theories/Merge.v
sha256: 77d1eff62fd325bcce14e23a1ba45c08b6c974ce8507f63b4748c00d52798f9a
model_sha256:
  formal/tlaplus/finalized_floor/ParentStateCache.tla: 9c40b1e5938d507dade3a607e7bf928b07d90de1b684c6b0d9ab2710fbf5e22f
  formal/tlaplus/finalized_floor/MC_ParentStateCache.cfg: 1c469f656ec66e9ff4a4748a35701132b76dd45ff44004fe1ffff602fae61f97
  formal/tlaplus/finalized_floor/MC_ParentStateCache_pre_fix.cfg: 9d90f06bea7f1254e3623b6ce80c912c8521bd23cfbd9a9a2351d4bc79adc15c
```

For any two nonempty parent lists that reach the cache, equal keys imply
the same first hash, the same multiset of secondary hashes and the same
context. The context includes the last finalized block, latest messages
and rejected deploy buffer mode. The genesis path bypasses this cache.

In [`compute_parents_post_state`](../../casper/src/rust/util/rholang/interpreter_util.rs),
the first hash selects the main parent. Its state lineage determines whether
the merge uses that parent or the [finalized floor](../casper/GLOSSARY.md#finalized-floor).
Sorting only the remaining hashes preserves this choice and permits cache
hits when secondary parents change order.

The [regression test](../../casper/tests/merging/floor_fallback_spec.rs)
compares both main-parent orders with fresh computations. It then adds a
marker to one cached result. Only a cache hit can return the marker after
the secondary parents change order. The test removes the marker before
it compares the merge results.

The [Rocq theorem](../../formal/rocq/finalized_floor/theories/Merge.v)
`parent_state_key_sound` covers arbitrary list lengths and duplicates.
It assumes that sorting permutes the input. The Rust binding relies on
`BlockHash` equality, slice sorting and structural key equality.
This claim does not prove validator liveness or equivalence of all
[merge scope](../Glossary.md#merge-scope) computations.

The [TLC gate](../../scripts/ci/check-tla-invariants.sh) must run both
[cache configurations](../../formal/tlaplus/finalized_floor/README.md#parent-state-cache)
in the pull request and full suites. The fixed key must pass. The old key
must produce a trace for `Inv_CacheMatchesFresh` with exit code 12.
The [gate test](../../scripts/ci/test-check-tla-invariants.sh) checks both
registrations and the workflow commands that select each suite.

Run `bash scripts/check-finalized-floor-ALL.sh` with Rocq and TLC available,
then `cargo test --locked -p casper --test mod merging::floor_fallback_spec`.
