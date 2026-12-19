#!/usr/bin/env bash
set -euo pipefail

API_ROOT=https://api.github.com
API_VERSION=2022-11-28
USER_AGENT=f1r3node-oci-soak-scheduler
TMP_FILES=()

cleanup() {
	if [ "${#TMP_FILES[@]}" -gt 0 ]; then
		rm -f "${TMP_FILES[@]}"
	fi
}
trap cleanup EXIT

required_config() {
	local name="$1"
	if [ -z "${!name:-}" ]; then
		printf '%s is required\n' "$name" >&2
		return 1
	fi
}

base64url() {
	openssl base64 -A | tr '+/' '-_' | tr -d '='
}

github_api() (
	TMP_FILES=()
	trap cleanup EXIT
	local method="$1" path="$2" token="$3" payload="${4:-}" response_file status curl_status attempt
	local attempts="${GITHUB_API_ATTEMPTS:-3}" retry_delay="${GITHUB_API_RETRY_DELAY_SECONDS:-2}"
	response_file="$(mktemp)"
	TMP_FILES+=("$response_file")
	local args=(
		--silent --show-error
		--connect-timeout 5
		--max-time 20
		--output "$response_file"
		--write-out '%{http_code}'
		--request "$method"
		--header 'Accept: application/vnd.github+json'
		--header "Authorization: Bearer $token"
		--header 'Content-Type: application/json'
		--header "User-Agent: $USER_AGENT"
		--header "X-GitHub-Api-Version: $API_VERSION"
	)
	if [ -n "$payload" ]; then
		args+=(--data "$payload")
	fi
	# Transport failures and 5xx are retried; 4xx are deterministic and are
	# not. The 2026-08-12T02:30Z slot was lost to a single intermittent TLS
	# handshake failure against api.github.com — one bad handshake must not
	# cost a night's soak. The retry loop lives here in bash because the
	# container's curl (Oracle Linux 8, 7.61) predates --retry-all-errors,
	# and plain --retry does not cover TLS failures. Worst case per call is
	# attempts x max-time plus the fixed delays, well inside the 120s
	# function timeout for the realistic instant-abort failure mode.
	for attempt in $(seq 1 "$attempts"); do
		curl_status=0
		status="$(curl "${args[@]}" "$API_ROOT$path")" || curl_status=$?
		if [ "$curl_status" -eq 0 ]; then
			case "$status" in
			5??) ;;
			*) break ;;
			esac
		fi
		if [ "$attempt" -lt "$attempts" ]; then
			printf 'GitHub API %s %s attempt %s/%s failed (curl exit %s, HTTP %s); retrying\n' \
				"$method" "$path" "$attempt" "$attempts" "$curl_status" "${status:-000}" >&2
			sleep "$retry_delay"
		fi
	done
	if [ "$curl_status" -ne 0 ]; then
		printf 'GitHub API %s %s failed: curl exit %s after %s attempt(s)\n' \
			"$method" "$path" "$curl_status" "$attempts" >&2
		return 1
	fi
	case "$status" in
	200 | 201) cat "$response_file" ;;
	204) printf '{}\n' ;;
	*)
		printf 'GitHub API %s %s failed with %s\n' "$method" "$path" "$status" >&2
		return 1
		;;
	esac
)

read_private_key() {
	required_config GITHUB_APP_PRIVATE_KEY_SECRET_OCID
	oci secrets secret-bundle get \
		--auth resource_principal \
		--secret-id "$GITHUB_APP_PRIVATE_KEY_SECRET_OCID" \
		--stage CURRENT \
		--query 'data."secret-bundle-content".content' \
		--raw-output |
		base64 -d
}

github_installation_token() (
	set -e
	TMP_FILES=()
	trap cleanup EXIT
	local now_epoch="$1" private_key_file header claims signing_input signature app_jwt result token
	required_config GITHUB_APP_ID
	required_config GITHUB_APP_INSTALLATION_ID
	private_key_file="$(mktemp)"
	TMP_FILES+=("$private_key_file")
	chmod 600 "$private_key_file"
	read_private_key >"$private_key_file"
	[ -s "$private_key_file" ] || {
		echo 'OCI Vault returned an empty GitHub App private key' >&2
		return 1
	}
	header="$(printf '%s' '{"alg":"RS256","typ":"JWT"}' | base64url)"
	claims="$(jq -cn \
		--argjson iat "$((now_epoch - 60))" \
		--argjson exp "$((now_epoch + 540))" \
		--arg iss "$GITHUB_APP_ID" \
		'{iat:$iat,exp:$exp,iss:$iss}' |
		base64url)"
	signing_input="${header}.${claims}"
	signature="$(printf '%s' "$signing_input" |
		openssl dgst -sha256 -sign "$private_key_file" |
		base64url)"
	app_jwt="${signing_input}.${signature}"
	result="$(github_api POST \
		"/app/installations/${GITHUB_APP_INSTALLATION_ID}/access_tokens" \
		"$app_jwt" \
		'{"permissions":{"actions":"write"}}')"
	token="$(jq -er '.token | select(type == "string" and length > 0)' <<<"$result")" || return 1
	printf '%s\n' "$token"
)
