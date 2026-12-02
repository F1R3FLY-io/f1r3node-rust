#!/usr/bin/env bash
set -euo pipefail
usage() {
    printf 'Usage: soak-cleanup-import.sh --kit DIR --payloads DIR [--root DIR]\n' >&2
    exit 2
}
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)"
kit=""
payloads=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        --kit) kit="$2"; shift 2 ;;
        --payloads) payloads="$2"; shift 2 ;;
        --root) ROOT="$(cd "$2" && pwd -P)"; shift 2 ;;
        *) usage ;;
    esac
done
[ -n "$kit" ] && [ -n "$payloads" ] || usage
kit="$(cd "$kit" && pwd -P)"
payloads="$(cd "$payloads" && pwd -P)"
cd "$ROOT"
reject() { printf '%s\n' "$1" >&2; exit 4; }
signers="$(git config --local --get cbc.acceptanceAllowedSigners)" || reject 'Set cbc.acceptanceAllowedSigners first.'
[ -f "$signers" ] || reject 'The allowed-signers file does not exist.'
inventory=docs/casper/soak-cleanup-acceptance.json
name=soak-cleanup-set.json
unsigned="$payloads/$name"
approval="$kit/$name"
for directory in "$kit" "$payloads"; do
    extra="$(find "$directory" -mindepth 1 -maxdepth 1 ! -name "$name" ! -name "$name.sig" -print -quit)"
    [ -z "$extra" ] || reject "The kit has a file other than the set approval: $(basename "$extra")"
done
[ -f "$unsigned" ] || reject "Missing unsigned payload: $name"
[ -f "$approval" ] || reject "Missing approval: $name"
[ -s "$approval.sig" ] || reject "Missing signature: $name.sig"
jq -n -e --slurpfile signed "$approval" --slurpfile original "$unsigned" \
    '($signed[0]|del(.accepted_by,.approved_at,.approval_ref)) == ($original[0]|del(.accepted_by,.approved_at,.approval_ref))' \
    >/dev/null || reject "The approval differs from its unsigned payload: $name"
jq -e --arg inventory "$inventory" \
    '.schema=="cbc-acceptance-set/v1" and .inventory==$inventory and (.accepted_by|length>0) and (.approved_at|length>0) and (.approval_ref|length>0)' \
    "$approval" >/dev/null || reject "The approval is incomplete: $name"
ssh-keygen -Y verify -f "$signers" -I "$(jq -r .accepted_by "$approval")" -n cbc-acceptance \
    -s "$approval.sig" <"$approval" >/dev/null 2>&1 || reject "The signature does not verify for its principal: $name"
current="$(bash scripts/cbc.sh set-acceptance-payload "$inventory" 2>/dev/null)" ||
    reject "The approval no longer binds the current sources and evidence: $name"
jq -n -e --argjson current "$current" --slurpfile original "$unsigned" '$current == $original[0]' >/dev/null ||
    reject "The approval no longer binds the current sources and evidence: $name"
bash scripts/cbc.sh accept-set "$inventory" --approval "$approval" --signature "$approval.sig" >/dev/null
printf 'Set approval imported for %s, covering %s artifacts.\n' "$(jq -r .accepted_by "$approval")" "$(jq '.manifest|length' "$approval")"
bash scripts/ci/check-soak-cleanup.sh --root "$ROOT" | jq -c '{status,gaps}'
