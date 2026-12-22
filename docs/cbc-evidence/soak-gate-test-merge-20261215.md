# Soak-gate test: merged-source binding

The [soak release-gates claim](../claims/soak-release-gates.md) lists `.github/scripts/test-soak-gate.sh` as a test artifact. This report records its [binding](../Glossary.md#binding) for the staged merge of `e06e81fa` and `0c9f0d29` on 2026-12-15.

The changed test replaces an assertion about the old GitHub dispatch payload with a call to [the OCI checkpoint-dispatch fixture](../../oci/soak-checkpoint-dispatch/test-handler.sh). The test script runs with `set -euo pipefail`; a failed fixture call stops the test. The OCI fixture checks the accepted artifact identity and rejects unrelated requests. This is test coverage for the new dispatch path.

| Command | Result |
| --- | --- |
| `bash .github/scripts/test-soak-gate.sh` | Exit 0; includes checkpoint-dispatch fixture |
| `bash .github/scripts/test-ca-soak-dispatch.sh` | Exit 0 |
| `bash .github/scripts/test-soak-schedule-routing.sh` | Exit 0 |
| `bash .github/scripts/check-workflow-invariants.sh` | Exit 0 |

These local checks support a source-bound [discharge](../Glossary.md#discharge) of the changed test artifact. They do not establish the live `ca-item` or `ca-release` soak outcomes that the claim still lists as pending.

| File | SHA-256 |
| --- | --- |
| `.github/scripts/test-soak-gate.sh` | `7c5fc1655a65fd21930c5802923d0a9311b6d670129176e2106abe63248e5a7d` |
| `oci/soak-checkpoint-dispatch/test-handler.sh` | `fce12a6d239fdc11e025ecbc089372b97863c1a8c319cb0e7c8d53396c602de2` |
| `.github/actions/soak-segment/action.yml` | `056945960b212be2f0855f7355aa2743df1468d01c555ccbfba50a282c3a42e3` |
| `.github/workflows/merge-recovery-soak.yml` | `3a6eca1f083eeaf011f421121c39a8dbd5e27f797bf17db4e9900366ac434fd8` |
| `docs/claims/soak-release-gates.md` | `484316c05819799bd7b7ab1ba6818c7c445572e1e4aae7dc7c92d7caba978e79` |
