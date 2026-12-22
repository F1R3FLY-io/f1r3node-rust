#!/usr/bin/env bash
set -euo pipefail

source "$(dirname "${BASH_SOURCE[0]}")/github-app.sh"

epoch_format() {
	local epoch="$1" zone="$2" format="$3"
	if date -u -d @0 +%s >/dev/null 2>&1; then
		TZ="$zone" date -d "@$epoch" "+$format"
	else
		TZ="$zone" date -r "$epoch" "+$format"
	fi
}

utc_slot_epoch() {
	local now_epoch="$1" hour="$2" day candidate
	day="$(epoch_format "$now_epoch" UTC %F)"
	if date -u -d @0 +%s >/dev/null 2>&1; then
		candidate="$(date -u -d "$day ${hour}:30:00" +%s)"
	else
		candidate="$(TZ=UTC date -j -f '%Y-%m-%d %H:%M:%S' "$day ${hour}:30:00" +%s)"
	fi
	if [ "$candidate" -gt "$now_epoch" ]; then
		candidate=$((candidate - 86400))
	fi
	printf '%s\n' "$candidate"
}

resolve_slot() {
	local now_epoch="$1" hour="$2" max_delay="$3"
	case "$hour" in
	2 | 3) ;;
	*)
		echo 'slot_hour_utc must be 2 or 3' >&2
		return 1
		;;
	esac
	case "$max_delay" in
	'' | *[!0-9]*)
		echo 'MAX_TRIGGER_DELAY_SECONDS must be a non-negative integer' >&2
		return 1
		;;
	esac
	local slot_epoch delay pacific_hm pacific_weekday series target_ref duration
	slot_epoch="$(utc_slot_epoch "$now_epoch" "$hour")"
	delay=$((now_epoch - slot_epoch))
	if [ "$delay" -gt "$max_delay" ]; then
		printf 'scheduled invocation is %ss late; limit is %ss\n' "$delay" "$max_delay" >&2
		return 1
	fi
	pacific_hm="$(epoch_format "$slot_epoch" America/Los_Angeles %H%M)"
	pacific_weekday="$(epoch_format "$slot_epoch" America/Los_Angeles %u)"
	if [ "$pacific_hm" != 1930 ] || [ "$pacific_weekday" -lt 1 ] || [ "$pacific_weekday" -gt 5 ]; then
		return 10
	fi
	if [ "$pacific_weekday" -eq 5 ]; then
		series=weekend
		target_ref=master
		duration=weekend-60h
	else
		series=daily
		target_ref=dev
		duration=daily-24h
	fi
	printf '%s\t%s\t%s\t%s\n' "$slot_epoch" "$series" "$target_ref" "$duration"
}

workflow_api_path() {
	required_config GITHUB_REPOSITORY
	required_config GITHUB_WORKFLOW
	if ! [[ "$GITHUB_REPOSITORY" =~ ^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$ ]]; then
		echo 'GITHUB_REPOSITORY must have owner/repository form' >&2
		return 1
	fi
	if ! [[ "$GITHUB_WORKFLOW" =~ ^[A-Za-z0-9_.-]+$ ]]; then
		echo 'GITHUB_WORKFLOW must be a workflow file name' >&2
		return 1
	fi
	printf '/repos/%s/actions/workflows/%s' "$GITHUB_REPOSITORY" "$GITHUB_WORKFLOW"
}

# A 204 from the dispatch POST only means GitHub accepted the event, and the
# scheduling stack above this handler treats any zero exit as proof the slot
# was served (hotwrap masks handler failures as successful invocations, and
# the Resource Scheduler work request ignores the response body entirely).
# Polling until the [scheduled:<epoch>] run actually exists is therefore the
# only place "the soak is really launched" can be asserted; a dispatch that
# never materializes becomes a nonzero exit instead of a silent no-op.
verify_dispatched_run() {
	local token="$1" workflow_path="$2" title="$3" attempt runs
	local attempts="${DISPATCH_VERIFY_ATTEMPTS:-6}" delay="${DISPATCH_VERIFY_DELAY_SECONDS:-5}"
	for attempt in $(seq 1 "$attempts"); do
		sleep "$delay"
		if runs="$(github_api GET "${workflow_path}/runs?event=workflow_dispatch&per_page=100" "$token")" &&
			jq -e --arg title "$title" \
				'.workflow_runs[]? | select(.display_title == $title)' <<<"$runs" >/dev/null; then
			return 0
		fi
	done
	printf 'dispatch was accepted but no run titled "%s" appeared after %s check(s)\n' \
		"$title" "$attempts" >&2
	return 1
}

dispatch_slot() {
	local token="$1" slot_epoch="$2" series="$3" target_ref="$4" duration="$5"
	local workflow_path title runs payload
	workflow_path="$(workflow_api_path)"
	title="Merge Recovery Soak [scheduled:${slot_epoch}]"
	runs="$(github_api GET "${workflow_path}/runs?event=workflow_dispatch&per_page=100" "$token")"
	if jq -e --arg title "$title" '.workflow_runs[]? | select(.display_title == $title)' <<<"$runs" >/dev/null; then
		jq -cn --argjson slot_epoch "$slot_epoch" --arg series "$series" \
			'{status:"duplicate",slot_epoch:$slot_epoch,series:$series}'
		return 0
	fi
	payload="$(jq -cn \
		--arg ref "${GITHUB_WORKFLOW_REF:-master}" \
		--arg target_ref "$target_ref" \
		--arg duration "$duration" \
		--arg slot_epoch "$slot_epoch" \
		'{ref:$ref,inputs:{target_ref:$target_ref,duration:$duration,scheduled_slot_epoch:$slot_epoch}}')"
	github_api POST "${workflow_path}/dispatches" "$token" "$payload" >/dev/null || return 1
	verify_dispatched_run "$token" "$workflow_path" "$title" || return 1
	jq -cn --argjson slot_epoch "$slot_epoch" --arg series "$series" \
		'{status:"dispatched",slot_epoch:$slot_epoch,series:$series}'
}

main() {
	local payload hour max_delay now_epoch slot status slot_epoch series target_ref duration token result pacific_slot
	payload="$(cat)"
	hour="$(jq -er '.slot_hour_utc | select(type == "number" and (. == 2 or . == 3))' <<<"$payload")" || {
		echo 'slot_hour_utc must be 2 or 3' >&2
		return 1
	}
	max_delay="${MAX_TRIGGER_DELAY_SECONDS:-900}"
	now_epoch="${NOW_EPOCH:-$(date -u +%s)}"
	set +e
	slot="$(resolve_slot "$now_epoch" "$hour" "$max_delay")"
	status=$?
	set -e
	if [ "$status" -eq 10 ]; then
		jq -cn --argjson slot_hour_utc "$hour" '{status:"ineligible",slot_hour_utc:$slot_hour_utc}'
		return 0
	fi
	[ "$status" -eq 0 ] || return "$status"
	IFS=$'\t' read -r slot_epoch series target_ref duration <<<"$slot"
	token="$(github_installation_token "$now_epoch")"
	result="$(dispatch_slot "$token" "$slot_epoch" "$series" "$target_ref" "$duration")"
	pacific_slot="$(epoch_format "$slot_epoch" America/Los_Angeles '%Y-%m-%dT%H:%M:%S%z')"
	jq -c --arg pacific_slot "$pacific_slot" '. + {pacific_slot:$pacific_slot}' <<<"$result"
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
	main
fi
