# Failed deploy accounting during merge

- `finality/deploy_lifecycle.rs`. Fee and vault effects from failed executions do not settle the executions as Finalized. The expiry bound saturates on overflow and the reconciliation horizon includes the merge floor-distance allowance.
- `merging/deploy_chain_index.rs`. A surviving chain exposes only successful user deploy signatures as applied, while retaining the accounting effects of failed user deploys.
- `rholang/replay_runtime.rs`. Cost-accounted replay rejects failed-deploy logs with inconsistent status, cost or user event boundaries before replaying the deploy.
- `merging/dag_merger.rs`. Merge retains the accounting effects of failed deploys in surviving chains and excludes their signatures from applied_from_scope.
- `util/rholang/runtime_manager.rs`. Equal parent state cache keys preserve the main parent, the multiset of secondary hashes and the snapshot and buffer context. Replay validates failed log boundaries before looking up the cache, whose input identity includes the processed failed deploy.
