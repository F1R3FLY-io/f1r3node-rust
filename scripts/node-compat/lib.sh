#!/usr/bin/env bash

PIDS=()
FAILED=0
RUNNING_TEXT="Making a transition to Running state"

die() {
    echo "error: $1" >&2
    exit 2
}

pass() { echo "PASS  $1"; }

fail() {
    echo "FAIL  $1"
    FAILED=1
}

require_tools() {
    local tool
    for tool in "$@"; do
        command -v "$tool" > /dev/null || die "$tool is not installed"
    done
}

make_work() {
    if [[ -z "$WORK" ]]; then
        WORK=$(mktemp -d "${TMPDIR:-/tmp}/node-compat.XXXXXX")
    else
        mkdir -p "$WORK"
        WORK=$(cd "$WORK" && pwd)
    fi
}

stop_nodes() {
    local pid
    for pid in "${PIDS[@]:-}"; do
        [[ -n "$pid" ]] || continue
        kill "$pid" 2> /dev/null || true
    done
    for pid in "${PIDS[@]:-}"; do
        [[ -n "$pid" ]] || continue
        wait "$pid" 2> /dev/null || true
    done
    PIDS=()
}

finish() {
    local status=$?
    stop_nodes
    if ((status == 0 && FAILED == 0 && KEEP == 0)); then
        rm -rf "$WORK"
    else
        echo "Work directory: $WORK"
    fi
}

show_logs() {
    local dir=$1 name
    shift
    for name in "$@"; do
        [[ -f "$dir/$name.log" ]] || continue
        echo "--- last lines of $dir/$name.log"
        tail -n 40 "$dir/$name.log"
    done
}

get_json() {
    curl -fsS --max-time 5 "http://127.0.0.1:$1/api/$2" 2> /dev/null
}

status_of() {
    get_json "$1" status
}

wait_until() {
    local deadline=$((SECONDS + TIMEOUT))
    until "$@"; do
        ((SECONDS < deadline)) || return 1
        sleep 2
    done
}

alive() {
    kill -0 "$1" 2> /dev/null
}

has_status() {
    alive "$2" || return 0
    status_of "$1" > /dev/null
}

address_of() {
    status_of "$1" | jq -er '.address'
}

node_id_of() {
    local address
    address=$(address_of "$1") || return 1
    address=${address#rnode://}
    echo "${address%%@*}"
}

lists_peer() {
    local port=$1 peer_id=$2
    status_of "$port" | jq -e --arg id "$peer_id" \
        '.peers >= 1 and ([.peerList[] | select(.nodeId == $id and .isConnected)] | length >= 1)' > /dev/null
}

log_has() {
    grep -qF "$2" "$1"
}

is_running() {
    log_has "$1" "$RUNNING_TEXT"
}

finalized_number() {
    get_json "$1" last-finalized-block | jq -er '.blockInfo.blockNumber'
}

finalized_hash() {
    get_json "$1" last-finalized-block | jq -er '.blockInfo.blockHash'
}

has_finalized() {
    finalized_number "$1" > /dev/null
}

finalized_after() {
    local number
    number=$(finalized_number "$1") && ((number > $2))
}

has_block_at() {
    get_json "$1" "blocks/$2/$2" \
        | jq -e --arg hash "$3" '[.[] | select(.blockInfo.blockHash == $hash)] | length >= 1' > /dev/null
}

is_finalized() {
    get_json "$1" "is-finalized/$2" | jq -e '. == true' > /dev/null
}

start_node() {
    local program=$1 dir=$2 name=$3 first_port=$4
    shift 4
    (
        cd "$dir" || exit 1
        exec "$program" --log-sink=stdout run \
            --config-file="$dir/$name.conf" \
            --host=127.0.0.1 \
            --network-id="$NETWORK_ID" \
            --no-upnp \
            --allow-private-addresses \
            --protocol-port="$first_port" \
            --api-port-grpc-external="$((first_port + 1))" \
            --api-port-grpc-internal="$((first_port + 2))" \
            --api-port-http="$((first_port + 3))" \
            --discovery-port="$((first_port + 4))" \
            --api-port-admin-http="$((first_port + 5))" \
            "$@" > "$dir/$name.log" 2>&1
    ) &
    PIDS+=("$!")
}

last_pid() {
    echo "${PIDS[${#PIDS[@]} - 1]}"
}
