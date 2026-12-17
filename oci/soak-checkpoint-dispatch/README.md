# Soak checkpoint dispatch

The [soak harness](../../docs/Glossary.md#soak-harness) can run longer than the lifetime of the GitHub job token.
Each completed checkpoint upload supplies an artifact ID to the [segment action](../../.github/actions/soak-segment/action.yml).
The action invokes a separate OCI Function with the runner's instance principal.
The Function uses the [scheduler](../soak-scheduler/README.md) App to obtain a fresh installation token.
The runner receives only the dispatch result and artifact ID.

## Trust and permissions

The Function accepts checkpoints from an active `merge-recovery-soak.yml` run on `master`.
It checks the run attempt, gate, artifact name, and artifact ownership against GitHub.
It can dispatch only [the checkpoint publisher](../../.github/workflows/soak-checkpoint-publish.yml) on `master`.
The publisher checks the summary metadata before it updates Pages or the gate status.
The gate accepts the scheduler bot by name and numeric ID. It also accepts the original GitHub Actions bot for runs in progress.

The deployment grants the Function access to the scheduler App secret in OCI Vault.
The `ci-runner-ephemeral` group can read and invoke this Function.
The group covers all instances in the runner compartment. Review that scope before deployment.
The Function retries artifact lookups to allow for upload visibility. It sends the dispatch request once to avoid duplicate runs after an ambiguous response.

## Deployment

Deploy before promotion to `master`. Use the scheduler's OCI profile, region, and registry login.
The [deployment script](../../scripts/oci/deploy-soak-checkpoint-dispatch.sh) reads the existing scheduler configuration and uses the same image definition.
It creates or updates a separate Function, dynamic group, and policy. It does not change the schedule.

1. Run `bash scripts/oci/test-fn-deploy.sh` and `bash .github/scripts/test-soak-gate.sh`.
2. Run `bash scripts/oci/deploy-soak-checkpoint-dispatch.sh` after deployment approval.
3. Set the GitHub Actions repository variable `SOAK_CHECKPOINT_FUNCTION_ID` to the returned Function OCID.
4. Confirm that the runner can invoke the Function after the IAM policy propagates.
5. On a weekend run, verify that a checkpoint after hour 24 updates the dashboard. Match the run ID and attempt.
6. Confirm the final report still publishes. Check the gate status separately for release train runs.

If the variable is missing or the Function rejects a request, the runner logs a warning and continues.
A successful invocation confirms dispatch only. Check the publisher run for the deployment result.
To suspend checkpoint requests, clear the variable before the next soak.
To roll back, restore the previous Function image and configuration before the next checkpoint.
