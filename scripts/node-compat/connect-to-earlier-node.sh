#!/usr/bin/env bash
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
EARLIER_REF=9482dc11c7125d53f2f7b63aeb123e853002a4c7
NODE_NEW=${NODE_NEW:-}
NODE_EARLIER=${NODE_EARLIER:-}
WORK=${WORK:-}
PROFILE=
WITH_BLOCK=0
KEEP=0
TIMEOUT=600
PORT_BASE=41400
CONF="$ROOT/run-local/conf/standalone.conf"
GENESIS="$ROOT/run-local/genesis/standalone"
RUNNING_TEXT="Making a transition to Running state"

usage() {
    cat <<'TEXT'
Usage: connect-to-earlier-node.sh [options]

Starts two node programs on 127.0.0.1, one built from this checkout and one
built from an earlier commit, and checks that they connect. It does this two
times: first the earlier program is the bootstrap node and the new program
joins it, then the roles change.

Checks for each direction:
  1  each node lists the other node as a connected peer
  2  the joining node receives the approved block and goes to the Running state
  3  (with --with-block) a block that the bootstrap node proposes after the
     join becomes the last finalized block of the joining node, and the
     bootstrap node has the same block at that height

Options:
  --earlier-ref REF      commit, tag or branch of the earlier program
                         (default 9482dc11c7125d53f2f7b63aeb123e853002a4c7)
  --node-new PATH        use this program as the new node, do not build it
  --node-earlier PATH    use this program as the earlier node, do not build it
  --profile NAME         transport profile of the new node (default: the
                         default of the program)
  --with-block           also do check 3
  --timeout SECONDS      limit for each wait (default 600)
  --port-base PORT       first of 12 ports on 127.0.0.1 (default 41400)
  --work DIR             directory for sources, data and logs (default: a new
                         temporary directory)
  --keep                 do not delete the work directory after a pass
  --help                 print this text

Environment:
  STANDALONE_PRIVATE_KEY  validator key of the bootstrap node. When it is not
                          set, the development key in docker/.env.example is
                          used.
  EARLIER_TARGET_DIR      build directory of the earlier program (default
                          target/earlier-<commit> in this checkout)
  NODE_NEW, NODE_EARLIER, WORK  same as the options

Exit status: 0 when each check passes, 1 when a check fails, 2 for a usage
or setup error. After a failure the work directory stays.
TEXT
}

die() {
    echo "error: $1" >&2
    exit 2
}

while (($# > 0)); do
    case "$1" in
        --earlier-ref) EARLIER_REF=${2:?}; shift ;;
        --node-new) NODE_NEW=${2:?}; shift ;;
        --node-earlier) NODE_EARLIER=${2:?}; shift ;;
        --profile) PROFILE=${2:?}; shift ;;
        --with-block) WITH_BLOCK=1 ;;
        --timeout) TIMEOUT=${2:?}; shift ;;
        --port-base) PORT_BASE=${2:?}; shift ;;
        --work) WORK=${2:?}; shift ;;
        --keep) KEEP=1 ;;
        --help) usage; exit 0 ;;
        *) usage >&2; die "unknown argument: $1" ;;
    esac
    shift
done

for tool in curl jq git tar; do
    command -v "$tool" > /dev/null || die "$tool is not installed"
done
[[ "$TIMEOUT" =~ ^[1-9][0-9]*$ ]] || die "--timeout must be a positive integer"
[[ "$PORT_BASE" =~ ^[1-9][0-9]*$ ]] || die "--port-base must be a positive integer"
[[ -f "$CONF" ]] || die "configuration not found: $CONF"
[[ -f "$GENESIS/bonds.txt" && -f "$GENESIS/wallets.txt" ]] || die "genesis files not found in $GENESIS"

KEY=${STANDALONE_PRIVATE_KEY:-}
if [[ -z "$KEY" ]]; then
    KEY=$(sed -n 's/^STANDALONE_PRIVATE_KEY=//p' "$ROOT/docker/.env.example" | head -n 1)
fi
[[ -n "$KEY" ]] || die "STANDALONE_PRIVATE_KEY is not set and docker/.env.example has no key"
NETWORK_ID=$(sed -n 's/^ *network-id = "\(.*\)"$/\1/p' "$CONF" | head -n 1)
[[ -n "$NETWORK_ID" ]] || die "no network-id in $CONF"

if [[ -z "$WORK" ]]; then
    WORK=$(mktemp -d "${TMPDIR:-/tmp}/node-compat.XXXXXX")
else
    mkdir -p "$WORK"
    WORK=$(cd "$WORK" && pwd)
fi

PIDS=()
FAILED=0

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
trap finish EXIT

if [[ -z "$NODE_NEW" ]]; then
    echo "Building the new program from $ROOT"
    (cd "$ROOT" && cargo build -p node)
    NODE_NEW="${CARGO_TARGET_DIR:-$ROOT/target}/debug/node"
fi
[[ -x "$NODE_NEW" ]] || die "new program not found: $NODE_NEW"

if [[ -z "$NODE_EARLIER" ]]; then
    EARLIER_COMMIT=$(git -C "$ROOT" rev-parse --verify --quiet "$EARLIER_REF^{commit}") \
        || die "the earlier reference is not in this repository: $EARLIER_REF"
    EARLIER_SRC="$WORK/earlier-src"
    EARLIER_TARGET=${EARLIER_TARGET_DIR:-$ROOT/target/earlier-$EARLIER_COMMIT}
    echo "Building the earlier program from $EARLIER_COMMIT"
    rm -rf "$EARLIER_SRC"
    mkdir -p "$EARLIER_SRC"
    git -C "$ROOT" archive "$EARLIER_COMMIT" | tar -x -C "$EARLIER_SRC"
    (cd "$EARLIER_SRC" && CARGO_TARGET_DIR="$EARLIER_TARGET" cargo build -p node)
    NODE_EARLIER="$EARLIER_TARGET/debug/node"
fi
[[ -x "$NODE_EARLIER" ]] || die "earlier program not found: $NODE_EARLIER"

echo "New program:     $NODE_NEW"
echo "Earlier program: $NODE_EARLIER"

pass() { echo "PASS  $1"; }

fail() {
    echo "FAIL  $1"
    FAILED=1
}

show_logs() {
    local dir=$1 name
    for name in bootstrap joiner; do
        [[ -f "$dir/$name.log" ]] || continue
        echo "--- last lines of $dir/$name.log"
        tail -n 40 "$dir/$name.log"
    done
}

status_of() {
    curl -fsS --max-time 5 "http://127.0.0.1:$1/api/status" 2> /dev/null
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

lists_peer() {
    local port=$1 peer_id=$2
    status_of "$port" | jq -e --arg id "$peer_id" \
        '.peers >= 1 and ([.peerList[] | select(.nodeId == $id and .isConnected)] | length >= 1)' > /dev/null
}

log_has() {
    grep -qF "$2" "$1"
}

finalized_number() {
    curl -fsS --max-time 5 "http://127.0.0.1:$1/api/last-finalized-block" 2> /dev/null \
        | jq -er '.blockInfo.blockNumber'
}

finalized_hash() {
    curl -fsS --max-time 5 "http://127.0.0.1:$1/api/last-finalized-block" 2> /dev/null \
        | jq -er '.blockInfo.blockHash'
}

has_finalized() {
    finalized_number "$1" > /dev/null
}

finalized_after() {
    local number
    number=$(finalized_number "$1") && ((number > $2))
}

has_block_at() {
    curl -fsS --max-time 5 "http://127.0.0.1:$1/api/blocks/$2/$2" 2> /dev/null \
        | jq -e --arg hash "$3" '[.[] | select(.blockInfo.blockHash == $hash)] | length >= 1' > /dev/null
}

node_id_of() {
    local address
    address=$(status_of "$1" | jq -er '.address') || return 1
    address=${address#rnode://}
    echo "${address%%@*}"
}

write_conf() {
    local kind=$1 data=$2 out=$3 is_new=$4
    sed "s#run-local/data/standalone#$data#g" "$CONF" > "$out"
    if [[ "$kind" == joiner ]]; then
        sed -i.bak \
            -e 's/^standalone = true/standalone = false/' \
            -e 's/ceremony-master-mode = true/ceremony-master-mode = false/' "$out"
        rm -f "$out.bak"
    fi
    if [[ "$is_new" == 1 && -n "$PROFILE" ]]; then
        printf '\ntls {\n  transport-profile = %s\n}\n' "$PROFILE" >> "$out"
    fi
}

start_node() {
    local program=$1 dir=$2 kind=$3 first_port=$4
    shift 4
    mkdir -p "$dir/$kind/genesis"
    cp "$GENESIS/bonds.txt" "$GENESIS/wallets.txt" "$dir/$kind/genesis/"
    (
        cd "$dir"
        exec "$program" --log-sink=stdout run \
            --config-file="$dir/$kind.conf" \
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
            "$@" > "$dir/$kind.log" 2>&1
    ) &
    PIDS+=("$!")
}

run_direction() {
    local name=$1 bootstrap_program=$2 joiner_program=$3 bootstrap_is_new=$4
    local joiner_is_new=$((1 - bootstrap_is_new))
    local dir="$WORK/$name"
    local bootstrap_port=$PORT_BASE
    local joiner_port=$((PORT_BASE + 6))
    local bootstrap_http=$((bootstrap_port + 3))
    local joiner_http=$((joiner_port + 3))
    local bootstrap_pid joiner_pid bootstrap_address bootstrap_id joiner_id start_number block_number block_hash

    echo
    echo "Direction: $name"
    rm -rf "$dir"
    mkdir -p "$dir"
    write_conf bootstrap "$dir/bootstrap" "$dir/bootstrap.conf" "$bootstrap_is_new"
    write_conf joiner "$dir/joiner" "$dir/joiner.conf" "$joiner_is_new"

    start_node "$bootstrap_program" "$dir" bootstrap "$bootstrap_port" -s --validator-private-key="$KEY"
    bootstrap_pid=${PIDS[${#PIDS[@]} - 1]}
    if ! wait_until has_status "$bootstrap_http" "$bootstrap_pid" || ! alive "$bootstrap_pid"; then
        fail "$name: the bootstrap node did not start"
        show_logs "$dir"
        stop_nodes
        return
    fi
    bootstrap_address=$(status_of "$bootstrap_http" | jq -er '.address')
    bootstrap_id=$(node_id_of "$bootstrap_http")

    start_node "$joiner_program" "$dir" joiner "$joiner_port" --bootstrap="$bootstrap_address" --heartbeat-disabled
    joiner_pid=${PIDS[${#PIDS[@]} - 1]}
    if ! wait_until has_status "$joiner_http" "$joiner_pid" || ! alive "$joiner_pid"; then
        fail "$name: the joining node did not start"
        show_logs "$dir"
        stop_nodes
        return
    fi
    joiner_id=$(node_id_of "$joiner_http")

    if wait_until lists_peer "$joiner_http" "$bootstrap_id" && wait_until lists_peer "$bootstrap_http" "$joiner_id"; then
        pass "$name: check 1, each node lists the other node as a connected peer"
    else
        fail "$name: check 1, each node lists the other node as a connected peer"
        show_logs "$dir"
        stop_nodes
        return
    fi

    if wait_until log_has "$dir/joiner.log" "$RUNNING_TEXT"; then
        pass "$name: check 2, the joining node is in the Running state"
    else
        fail "$name: check 2, the joining node is in the Running state"
        show_logs "$dir"
        stop_nodes
        return
    fi

    if ((WITH_BLOCK == 1)); then
        if wait_until has_finalized "$bootstrap_http" \
            && start_number=$(finalized_number "$bootstrap_http") \
            && wait_until finalized_after "$joiner_http" "$start_number" \
            && block_number=$(finalized_number "$joiner_http") \
            && block_hash=$(finalized_hash "$joiner_http") \
            && wait_until has_block_at "$bootstrap_http" "$block_number" "$block_hash"; then
            pass "$name: check 3, block $block_number ($block_hash) is in the two nodes"
        else
            fail "$name: check 3, a later block of the bootstrap node is in the joining node"
            show_logs "$dir"
        fi
    fi

    if ! alive "$bootstrap_pid" || ! alive "$joiner_pid"; then
        fail "$name: a node stopped during the checks"
        show_logs "$dir"
    fi
    stop_nodes
}

run_direction new-joins-earlier "$NODE_EARLIER" "$NODE_NEW" 0
run_direction earlier-joins-new "$NODE_NEW" "$NODE_EARLIER" 1

echo
if ((FAILED == 0)); then
    echo "Each check passed."
    exit 0
fi
echo "A check failed."
exit 1
