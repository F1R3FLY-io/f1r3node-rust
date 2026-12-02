#!/usr/bin/env bash
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
READER="$ROOT/.github/scripts/read-system-integration-node-capabilities.sh"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

expect_failure() {
	if "$READER" "$1" >"$TMP/stdout" 2>"$TMP/stderr"; then
		printf 'expected capability validation to fail for %s\n' "$1" >&2
		exit 1
	fi
}

: >"$TMP/empty"
test -z "$("$READER" "$TMP/empty")"

cat >"$TMP/valid" <<'EOF'
# released node behavior
expired-deploy-admission
observer-missing-block-retry
EOF
printf '%s\n' expired-deploy-admission observer-missing-block-retry >"$TMP/expected"
"$READER" "$TMP/valid" >"$TMP/actual"
cmp "$TMP/expected" "$TMP/actual"

printf '%s\n' 'Invalid-Capability' >"$TMP/invalid"
expect_failure "$TMP/invalid"

printf '%s\n' duplicate-capability duplicate-capability >"$TMP/duplicate"
expect_failure "$TMP/duplicate"

expect_failure "$TMP/missing"

for workflow in \
	"$ROOT/.github/workflows/_integration-pipeline.yml" \
	"$ROOT/.github/workflows/reusable-oci-validation.yml"; do
	grep -Fq 'NODE_CAPABILITIES=$(bash "$GITHUB_WORKSPACE/.github/scripts/read-system-integration-node-capabilities.sh"' "$workflow"
	grep -Fq 'done <<< "$NODE_CAPABILITIES"' "$workflow"
	grep -Fq '"${NODE_CAPABILITY_ARGS[@]}"' "$workflow"
	if grep -Fq 'done < <(bash' "$workflow"; then
		printf 'capability reader failure is masked by process substitution in %s\n' "$workflow" >&2
		exit 1
	fi
done

"$READER" "$ROOT/.github/system-integration-node-capabilities.txt" >/dev/null

expected_ref=$(grep '^SYSTEM_INTEGRATION_REF=' "$ROOT/.github/oci-validation.env" | cut -d= -f2-)
actual_ref=$(grep -E '^[[:space:]]*SYSTEM_INTEGRATION_REF:' "$ROOT/.github/workflows/_integration-pipeline.yml" | head -1 | sed -E 's/^[^:]*:[[:space:]]*//; s/[[:space:]]*(#.*)?$//; s/"//g')
test "$actual_ref" = "$expected_ref"
if grep -Eq '^[[:space:]]*SYSTEM_INTEGRATION_REF:' "$ROOT/.github/workflows/merge-recovery-soak.yml"; then
	printf 'merge-recovery-soak.yml must read the launcher pin from .github/oci-validation.env, not declare it\n' >&2
	exit 1
fi
grep -Fq 'ci-control/.github/scripts/read-system-integration-pin.sh ci-control/.github/oci-validation.env' "$ROOT/.github/workflows/merge-recovery-soak.yml"

printf 'system-integration node capability contract checks passed\n'
