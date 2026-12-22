#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
source "$ROOT/scripts/oci/lib/fn-deploy.sh"
fn_require_commands docker jq oci shasum
OCI_PROFILE="${OCI_PROFILE:-DEFAULT}"
config_file="${OCI_CLI_CONFIG_FILE:-$HOME/.oci/config}"
OCI_REGION="${OCI_REGION:-$(fn_config_value "$config_file" "$OCI_PROFILE" region)}"
TENANCY_OCID="${OCI_TENANCY_OCID:-$(fn_config_value "$config_file" "$OCI_PROFILE" tenancy)}"
OCI_COMPARTMENT_OCID="$(awk -F'"' '/^  CI_RUNNER_COMPARTMENT_OCID: "/ {print $2}' "$ROOT/.github/workflows/ci-runner-reaper.yml")"
[[ "$OCI_COMPARTMENT_OCID" =~ ^ocid1\.compartment\.[A-Za-z0-9._-]+$ ]]
: "${OCI_REGION:?}" "${TENANCY_OCID:?}"
application="$(fn_active_application_id f1r3node-ci-schedulers)"
: "${application:?No active scheduler application}"
scheduler="$(oci fn function list --profile "$OCI_PROFILE" --application-id "$application" --all |
	jq -er '.data[] | select(."display-name"=="f1r3node-soak-scheduler" and ."lifecycle-state"=="ACTIVE") | .id')"
config="$(oci fn function get --profile "$OCI_PROFILE" --function-id "$scheduler" |
	jq -ce '.data.config | select(.GITHUB_REPOSITORY=="F1R3FLY-io/f1r3node-rust") |
		{GITHUB_APP_ID,GITHUB_APP_INSTALLATION_ID,GITHUB_APP_PRIVATE_KEY_SECRET_OCID} |
		select(all(.[]; type=="string" and length>0))')"
secret="$(jq -er .GITHUB_APP_PRIVATE_KEY_SECRET_OCID <<<"$config")"
secret_compartment="$(oci vault secret get --profile "$OCI_PROFILE" --secret-id "$secret" |
	jq -er '.data | select(."lifecycle-state"=="ACTIVE") | ."compartment-id"')"
[[ "$secret" =~ ^ocid1\.vaultsecret\.[A-Za-z0-9._-]+$ ]]
[[ "$secret_compartment" =~ ^ocid1\.compartment\.[A-Za-z0-9._-]+$ ]]
namespace="$(oci os ns get --profile "$OCI_PROFILE" --query data --raw-output)"
context="$(mktemp -d)"
trap 'rm -rf "$context"' EXIT
cp "$ROOT/oci/soak-scheduler/"{Dockerfile,github-app.sh} "$ROOT/oci/soak-checkpoint-dispatch/handler.sh" "$context/"
tag="$(cd "$context" && shasum -a 256 Dockerfile github-app.sh handler.sh | shasum -a 256 | cut -c1-16)"
repository=f1r3node/soak-checkpoint-dispatch
image="$OCI_REGION.ocir.io/$namespace/$repository:$tag"
fn_build_and_push_image "$repository" "$context" "$image" >&2
name=f1r3node-soak-checkpoint-dispatch
function_id="$(fn_upsert_function "$application" "$name" "$image" "$config")"
[[ "$function_id" =~ ^ocid1\.fnfunc\.[A-Za-z0-9._-]+$ ]]
group=f1r3node_soak_checkpoint_function
fn_upsert_dynamic_group "$group" "ALL {resource.type='fnfunc', resource.id='$function_id'}" >/dev/null
statements="$(jq -cn \
	--arg secret "Allow dynamic-group $group to read secret-bundles in compartment id $secret_compartment where target.secret.id = '$secret'" \
	--argjson runner "$(fn_schedule_invoke_statements ci-runner-ephemeral "$function_id")" \
	'[$secret] + $runner')"
fn_upsert_policy "$name" "$statements" >/dev/null
printf '%s\n' "$function_id"
