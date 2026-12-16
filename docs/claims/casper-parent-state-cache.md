# Parent identity in the Casper merge cache

```yaml
claim_id: CLAIM-CASPER-PARENT-CACHE-001
artifacts:
  - casper/src/rust/util/rholang/interpreter_util.rs
  - casper/src/rust/util/rholang/runtime_manager.rs
status: mechanized
mechanization: formal/rocq/finalized_floor/theories/Merge.v
sha256: 77d1eff62fd325bcce14e23a1ba45c08b6c974ce8507f63b4748c00d52798f9a
```

For any two nonempty parent lists that reach the cache, equal keys imply
the same first hash, the same multiset of secondary hashes and the same
context. The context includes the last finalized block, latest messages
and rejected deploy buffer mode. The genesis path bypasses this cache.

The [Rocq theorem](../../formal/rocq/finalized_floor/theories/Merge.v)
`parent_state_key_sound` covers arbitrary list lengths and duplicates.
It assumes that sorting permutes the input. The Rust binding relies on
`BlockHash` equality, slice sorting and structural key equality.
This claim does not prove validator liveness or equivalence of all
[merge scope](../Glossary.md#merge-scope) computations.

See the [model bounds](../../formal/tlaplus/finalized_floor/README.md#parent-state-cache)
and [cache regressions](../../casper/tests/merging/floor_fallback_spec.rs).
Run `bash scripts/check-finalized-floor-ALL.sh` with Rocq and TLC available,
then `cargo test --locked -p casper --test mod merging::floor_fallback_spec`.
