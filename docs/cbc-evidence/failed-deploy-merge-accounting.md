# Failed deploy accounting verification

The [claims](../claims/failed-deploy-merge-accounting.md) were checked at `ba53cb11346f8ca6e152faa01a09141158a162e3`.

- The merge regressions check that a failed precharge retains vault effects, that a conflicting merge rejects the linked funding effects, and that failed user execution retains the fee while its rolled-back write stays absent.
- The regressions execute replay with its cache disabled and compare the recomputed root and merge dispositions. They reject inconsistent failed-deploy status, cost and event boundaries.
- The lifecycle regression checks that successful funding becomes finalized. Failed executions stay outside that membership and settle as failed when their window closes. The lifecycle suite also covers saturating bounds and reconciliation retention.
- The parent state cache regression covers main-parent identity and reordered secondary parents. Source review confirms failed-deploy validation precedes the replay cache lookup and the failed-deploy leaf is included in the hash.

```text
cargo test --locked -p casper --test mod merging::
test result: ok. 38 passed; 0 failed; 3 ignored; 0 measured; 1278 filtered out; finished in 80.42s
cargo test --locked -p casper --lib -- deploy_lifecycle::tests deploy_chain_index::tests
test result: ok. 25 passed; 0 failed; 0 ignored; 0 measured; 852 filtered out; finished in 4.07s
```
