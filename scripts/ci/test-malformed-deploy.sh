#!/usr/bin/env bash
set -euo pipefail

queue_http=${1:?expected queue HTTP URL followed by the node CLI command}
shift
status=$(curl -fsS --max-time 5 "$queue_http/api/status")
height=$(jq -er '.latestBlockNumber - 1' <<<"$status")
shard=$(jq -er '.shardId' <<<"$status")
price=$(jq -er '.minPhloPrice' <<<"$status")
reply=$(printf '%s\n' 'new x in {' | "$@" deploy 100000 "$price" "$height" \
    "$(openssl rand -hex 32)" /dev/null /dev/stdin "$shard")
deploy_id=$(sed -nE 's/^DeployId is: ([[:xdigit:]]{64})$/\1/p' <<<"$reply")
if [[ -z $deploy_id ]]; then
    echo "Queue did not acknowledge the malformed offered deploy with a 32-byte deploy ID: $reply" >&2
    exit 1
fi

verdict=
deadline=$((SECONDS + 45))
while (( SECONDS < deadline )); do
    verdict=$(curl -fsS --max-time 5 "$queue_http/api/deploy-finalization-status/$deploy_id")
    case $(jq -er '.state' <<<"$verdict") in
        Pending) sleep 1 ;;
        Rejected)
            if jq -e '(.detail // "") | startswith("rholang_bad_term:")' <<<"$verdict" >/dev/null; then
                jq -c . <<<"$verdict"
                exit 0
            fi
            echo "Malformed offered deploy was rejected for another reason: $verdict" >&2
            exit 1
            ;;
        *) echo "Unexpected verdict: $verdict" >&2; exit 1 ;;
    esac
done
echo "Malformed offered deploy did not reach Rejected: $verdict" >&2
exit 1
