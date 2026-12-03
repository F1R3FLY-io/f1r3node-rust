#!/usr/bin/env bash
set -euo pipefail
usage() {
    printf 'Usage: soak-cleanup-kit.sh --payloads DIR --pull-request N --signer PRINCIPAL --kit DIR [--root DIR]\n' >&2
    exit 2
}
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)"
payloads=""
pr=""
signer=""
kit=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        --payloads) payloads="$2"; shift 2 ;;
        --pull-request) pr="$2"; shift 2 ;;
        --signer) signer="$2"; shift 2 ;;
        --kit) kit="$2"; shift 2 ;;
        --root) ROOT="$(cd "$2" && pwd -P)"; shift 2 ;;
        *) usage ;;
    esac
done
[ -n "$payloads" ] && [ -n "$pr" ] && [ -n "$signer" ] && [ -n "$kit" ] || usage
[[ "$pr" =~ ^[1-9][0-9]*$ ]] || { printf 'The pull request must be a number.\n' >&2; exit 2; }
[[ "$signer" =~ ^[A-Za-z0-9][A-Za-z0-9._-]*$ ]] || { printf 'The signer must be a principal name.\n' >&2; exit 2; }
payloads="$(cd "$payloads" && pwd -P)"
[ ! -e "$kit" ] || { printf 'The kit directory already exists: %s\n' "$kit" >&2; exit 2; }
mkdir -p "$kit"
kit="$(cd "$kit" && pwd -P)"
for directory in "$payloads" "$kit"; do
    [[ "$directory/" != "$ROOT/"* ]] || { printf 'Keep the signing files outside the worktree: %s\n' "$directory" >&2; exit 2; }
done
inventory=docs/casper/soak-cleanup-acceptance.json
name=soak-cleanup-set.json
unsigned="$payloads/$name"
[ -f "$unsigned" ] || { printf 'The set payload is missing: %s\n' "$name" >&2; exit 2; }
extra="$(find "$payloads" -mindepth 1 -maxdepth 1 ! -name "$name" -print -quit)"
[ -z "$extra" ] || { printf 'The payload directory has more than the set payload: %s\n' "$(basename "$extra")" >&2; exit 2; }
jq -e '.accepted_by=="" and .approved_at=="" and .approval_ref==""' "$unsigned" >/dev/null ||
    { printf 'Not an unsigned approval: %s\n' "$name" >&2; exit 2; }
jq -e --arg inventory "$inventory" --slurpfile declared "$ROOT/$inventory" \
    '.schema=="cbc-acceptance-set/v1" and .inventory==$inventory and
     ([.manifest[].artifact]|sort)==($declared[0].artifacts|keys|sort)' "$unsigned" >/dev/null ||
    { printf 'Not the cleanup set approval: %s\n' "$name" >&2; exit 2; }
at="$(date -u +%FT%TZ)"
ref="https://github.com/F1R3FLY-io/f1r3node-rust/pull/$pr"
jq --arg by "$signer" --arg at "$at" --arg ref "$ref" \
    '.accepted_by=$by|.approved_at=$at|.approval_ref=$ref' "$unsigned" >"$kit/$name"
printf 'One set approval for %s, review %s, covering %s artifacts\n' "$signer" "$ref" "$(jq '.manifest|length' "$unsigned")"
printf 'Sign it in %s:\n' "$kit"
printf '  ssh-keygen -Y sign -f <private key> -n cbc-acceptance %s\n' "$name"
