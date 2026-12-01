# Chain quarantine model

The [area documentation](../../rocq/chain_quarantine/README.md) records the scope, bounds, negative controls, and Rust correspondence.
The model and all six configurations run in the TLA+ PR gate.

| Action | Rust implementation |
| --- | --- |
| `Read` | `RuntimeOps::get_consensus_parameters` and `hash_set_casper` |
| `Respond` | `WebApiImpl::get_epoch` for finalized and explicit blocks |

| Switch | Defect introduced when true |
| --- | --- |
| `UseLocal` | Return the local value in the HTTP response |
| `SkipAdoption` | Keep the local value during startup |
| `AcceptInvalid` | Start after an invalid or failed query |
| `MutateState` | Change the supplied state during the read |
| `UseWrongHash` | Read the parameter from a non-approved state hash |
