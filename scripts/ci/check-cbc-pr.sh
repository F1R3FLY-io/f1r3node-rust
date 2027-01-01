#!/usr/bin/env bash
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"
target=${1:?Usage: bash scripts/ci/check-cbc-pr.sh TARGET_REF}
head=$(git rev-parse HEAD)
base=$(git merge-base "$target" "$head")
printf 'CbC: checking %s from merge base %s\n' "$head" "$base"
pending=$(git status --porcelain --untracked-files=normal)
[[ -z $pending ]] || { echo 'CbC: check a clean PR head.' >&2; exit 1; }

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
git diff --no-renames --name-only --diff-filter=ACMT -z "$base" "$head" >"$tmp/changed"
git check-attr --source="$head" -z --stdin cbc <"$tmp/changed" >"$tmp/attributes"

declare -A selected=()
while IFS= read -r -d '' path && IFS= read -r -d '' attribute && IFS= read -r -d '' value; do
    if [[ $value == mandatory ]]; then selected["$path"]=1; fi
done <"$tmp/attributes"

read_attribute() {
    local file key
    IFS= read -r -d '' file
    IFS= read -r -d '' key
    IFS= read -r -d '' value
    [[ $file == "$path" && $key == "$attribute" ]]
}

if ! git diff --quiet "$base" "$head" -- ':(glob)**/.gitattributes'; then
    git ls-tree -rz --name-only "$head" >"$tmp/paths"
    policy=(cbc cbc-acceptance cbc-acceptance-set cbc-evidence)
    for revision in "$base" "$head"; do
        git check-attr --source="$revision" -z --stdin "${policy[@]}" <"$tmp/paths" >"$tmp/$revision"
    done
    while IFS= read -r -d '' path; do
        changed=false
        for attribute in "${policy[@]}"; do
            read_attribute <&3
            old_value=$value
            read_attribute <&4
            if [[ $attribute == cbc ]]; then mandatory=$value; fi
            if [[ $old_value != "$value" ]]; then changed=true; fi
        done
        if [[ $mandatory == mandatory && $changed == true ]]; then selected["$path"]=1; fi
    done <"$tmp/paths" 3<"$tmp/$base" 4<"$tmp/$head"
fi

if (( ${#selected[@]} == 0 )); then
    echo 'CbC: no changed mandatory artifacts.'
    exit 0
fi

cbc=scripts/cbc.sh
artifacts=("${!selected[@]}")
bash "$cbc" status --batch --json "${artifacts[@]}" >"$tmp/status"
jq -e --args 'map(.path) == $ARGS.positional' -- "${artifacts[@]}" <"$tmp/status" >/dev/null
jq -c '.[] | .path as $path |
    if (.claims | length) == 0 or .gate == "invalid_record" then . else .claims[] end |
    {path:$path, claim_id, gate}' "$tmp/status" >"$tmp/claims"

failed=0
while IFS= read -r row; do
    path=$(jq -r .path <<<"$row")
    claim=$(jq -r '.claim_id // empty' <<<"$row")
    gate=$(jq -r .gate <<<"$row")
    args=()
    if [[ -n $claim ]]; then args=(--claim-id "$claim"); fi
    printf 'CbC: %q [%s] %s\n' "$path" "${claim:-artifact}" "$gate"
    if [[ $gate != discharged && $gate != waived ]]; then
        failed=1
        continue
    fi
    if [[ $gate == waived && $(git check-attr cbc-acceptance -- "$path") != *": required" ]]; then
        ledger=$(bash "$cbc" attributes evidence-path "$path")
        if ! git diff --quiet "$base" "$head" -- ":(literal)$ledger"; then
            printf 'CbC: %q [%s] unsigned waiver differs from the merge base.\n' "$path" "${claim:-artifact}" >&2
            failed=1
        fi
    fi
    if ! bash "$cbc" acceptance-payload "$path" "${args[@]}" >/dev/null; then
        printf 'CbC: %q [%s] could not verify current source, claim and evidence.\n' "$path" "${claim:-artifact}" >&2
        failed=1
    fi
done <"$tmp/claims"
jq -e 'all(.[]; .gate == "discharged" or .gate == "waived")' "$tmp/status" >/dev/null || failed=1
exit "$failed"
