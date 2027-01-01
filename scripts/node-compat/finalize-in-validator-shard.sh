#!/usr/bin/env bash
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
NODE=${NODE:-}
WORK=${WORK:-}
KEYS=
PROTOCOL_VERSION=
SUITE=
EACH_VALIDATOR=0
REQUIRED_SIGNATURES=2
KEEP=0
TIMEOUT=900
PORT_BASE=41500
NETWORK_ID=local-validator-shard
CONF="$ROOT/docker/conf/default.conf"
VALIDATORS=(validator1 validator2 validator3)

source "$ROOT/scripts/node-compat/lib.sh"

usage() {
    cat <<'TEXT'
Usage: finalize-in-validator-shard.sh [options]

Starts a shard of one program on 127.0.0.1: one bootstrap node that is not
bonded and three validators. It checks that a block that one validator
proposes is finalized by the other two validators.

Options:
  --protocol-version N   protocol version of the shard (default: the default
                         of the program)
  --suite NAME           cryptographic suite of the shard (default: none)
  --node PATH            use this program, do not build it
  --keys DIR             directory with the keys and the genesis files (see
                         below; default: the development keys in
                         docker/.env.example and the files in docker/genesis)
  --each-validator       the check must pass for a block of each of the three
                         validators
  --required-signatures N
                         number of validators that must approve the genesis
                         block (default 2). With 0 the bootstrap node approves
                         the genesis block alone, and the validators do not
                         start as genesis validators.
  --timeout SECONDS      limit for each wait (default 900)
  --port-base PORT       first of 24 ports on 127.0.0.1 (default 41500)
  --work DIR             directory for data and logs (default: a new
                         temporary directory)
  --keep                 do not delete the work directory after a pass
  --help                 print this text

Files in the --keys directory:
  bonds.txt              one line for each validator
  wallets.txt            optional
  bootstrap.key          private key of the bootstrap node, hexadecimal text
  validator1.key, validator2.key, validator3.key
                         private key of each validator, hexadecimal text
  validator1.pub, validator2.pub, validator3.pub
                         public key of each validator, hexadecimal text, as in
                         bonds.txt

Environment:
  NODE, WORK             same as the options

Exit status: 0 when the check passes, 1 when it fails, 2 for a usage or setup
error. After a failure the work directory stays.
TEXT
}

while (($# > 0)); do
    case "$1" in
        --protocol-version) PROTOCOL_VERSION=${2:?}; shift ;;
        --suite) SUITE=${2:?}; shift ;;
        --node) NODE=${2:?}; shift ;;
        --keys) KEYS=${2:?}; shift ;;
        --each-validator) EACH_VALIDATOR=1 ;;
        --required-signatures) REQUIRED_SIGNATURES=${2:?}; shift ;;
        --timeout) TIMEOUT=${2:?}; shift ;;
        --port-base) PORT_BASE=${2:?}; shift ;;
        --work) WORK=${2:?}; shift ;;
        --keep) KEEP=1 ;;
        --help) usage; exit 0 ;;
        *) usage >&2; die "unknown argument: $1" ;;
    esac
    shift
done

require_tools curl jq
[[ "$TIMEOUT" =~ ^[1-9][0-9]*$ ]] || die "--timeout must be a positive integer"
[[ "$PORT_BASE" =~ ^[1-9][0-9]*$ ]] || die "--port-base must be a positive integer"
[[ -z "$PROTOCOL_VERSION" || "$PROTOCOL_VERSION" =~ ^[1-9][0-9]*$ ]] || die "--protocol-version must be a positive integer"
[[ "$REQUIRED_SIGNATURES" =~ ^[0-3]$ ]] || die "--required-signatures must be 0, 1, 2 or 3"
[[ -z "$SUITE" || "$SUITE" =~ ^[a-z0-9-]+$ ]] || die "--suite must be a suite name"
[[ -f "$CONF" ]] || die "configuration not found: $CONF"

declare -A PRIVATE_KEY=() PUBLIC_KEY=()

env_key() {
    sed -n "s/^$1=//p" "$ROOT/docker/.env.example" | head -n 1
}

load_keys() {
    local name upper
    if [[ -n "$KEYS" ]]; then
        KEYS=$(cd "$KEYS" && pwd) || die "keys directory not found"
        BONDS="$KEYS/bonds.txt"
        WALLETS="$KEYS/wallets.txt"
        [[ -f "$WALLETS" ]] || WALLETS="$ROOT/docker/genesis/wallets.txt"
        for name in bootstrap "${VALIDATORS[@]}"; do
            [[ -f "$KEYS/$name.key" ]] || die "key file not found: $KEYS/$name.key"
            PRIVATE_KEY[$name]=$(tr -d '[:space:]' < "$KEYS/$name.key")
        done
        for name in "${VALIDATORS[@]}"; do
            [[ -f "$KEYS/$name.pub" ]] || die "key file not found: $KEYS/$name.pub"
            PUBLIC_KEY[$name]=$(tr -d '[:space:]' < "$KEYS/$name.pub")
        done
    else
        BONDS="$ROOT/docker/genesis/bonds.txt"
        WALLETS="$ROOT/docker/genesis/wallets.txt"
        PRIVATE_KEY[bootstrap]=$(env_key BOOTSTRAP_PRIVATE_KEY)
        for name in "${VALIDATORS[@]}"; do
            upper=${name^^}
            PRIVATE_KEY[$name]=$(env_key "${upper}_PRIVATE_KEY")
            PUBLIC_KEY[$name]=$(env_key "${upper}_PUBLIC_KEY")
        done
    fi
    [[ -f "$BONDS" && -f "$WALLETS" ]] || die "genesis files not found: $BONDS, $WALLETS"
    for name in bootstrap "${VALIDATORS[@]}"; do
        [[ -n "${PRIVATE_KEY[$name]}" ]] || die "no private key for $name"
    done
    for name in "${VALIDATORS[@]}"; do
        [[ -n "${PUBLIC_KEY[$name]}" ]] || die "no public key for $name"
        grep -qF "${PUBLIC_KEY[$name]}" "$BONDS" || die "the public key of $name is not in $BONDS"
    done
}

validator_key_options() {
    KEY_OPTIONS=("--validator-public-key=${PUBLIC_KEY[$1]}" "--validator-private-key=${PRIVATE_KEY[$1]}")
}

bootstrap_key_options() {
    KEY_OPTIONS=("--validator-private-key=${PRIVATE_KEY[bootstrap]}")
}

load_keys
make_work
trap finish EXIT

if [[ -z "$NODE" ]]; then
    echo "Building the program from $ROOT"
    (cd "$ROOT" && cargo build -p node)
    NODE="${CARGO_TARGET_DIR:-$ROOT/target}/debug/node"
fi
[[ -x "$NODE" ]] || die "program not found: $NODE"

echo "Program: $NODE"
echo "Protocol version: ${PROTOCOL_VERSION:-default of the program}"
echo "Suite: ${SUITE:-none}"
echo "Required signatures: $REQUIRED_SIGNATURES"

DIR="$WORK/shard"
NAMES=(bootstrap "${VALIDATORS[@]}")
declare -A HTTP_PORT=() NODE_PID=()

prepare_node() {
    local name=$1 data="$DIR/$1"
    mkdir -p "$data/genesis"
    cp "$BONDS" "$data/genesis/bonds.txt"
    cp "$WALLETS" "$data/genesis/wallets.txt"
    {
        cat "$CONF"
        printf '\nstorage {\n  data-dir = "%s"\n}\n' "$data"
        printf 'tls {\n  certificate-path = "%s/node.certificate.pem"\n  key-path = "%s/node.key.pem"\n}\n' "$data" "$data"
        printf 'casper {\n  genesis-block-data {\n'
        printf '    genesis-data-dir = "%s/genesis"\n' "$data"
        printf '    bonds-file = "%s/genesis/bonds.txt"\n' "$data"
        printf '    wallets-file = "%s/genesis/wallets.txt"\n' "$data"
        [[ -z "$PROTOCOL_VERSION" ]] || printf '    protocol-version = %s\n' "$PROTOCOL_VERSION"
        [[ "$REQUIRED_SIGNATURES" =~ ^[0-3]$ ]] || die "--required-signatures must be 0, 1, 2 or 3"
[[ -z "$SUITE" ]] || printf '    suite = "%s"\n' "$SUITE"
        printf '  }\n}\n'
    } > "$DIR/$name.conf"
}

give_up() {
    fail "$1"
    show_logs "$DIR" "${NAMES[@]}"
    exit 1
}

node_started() {
    local name=$1
    if ! wait_until has_status "${HTTP_PORT[$name]}" "${NODE_PID[$name]}" || ! alive "${NODE_PID[$name]}"; then
        give_up "$name did not start"
    fi
}

all_running() {
    local name
    for name in "${VALIDATORS[@]}"; do
        alive "${NODE_PID[$name]}" || return 0
        is_running "$DIR/$name.log" || return 1
    done
}

all_alive() {
    local name
    for name in "${NAMES[@]}"; do
        alive "${NODE_PID[$name]}" || return 1
    done
}

validator_of() {
    local name
    for name in "${VALIDATORS[@]}"; do
        if [[ "${PUBLIC_KEY[$name]}" == "$1" ]]; then
            echo "$name"
            return 0
        fi
    done
    return 1
}

declare -A FOUND=()

finalized_by_others() {
    local proposer=$1 hash=$2 name
    for name in "${VALIDATORS[@]}"; do
        [[ "$name" == "$proposer" ]] && continue
        is_finalized "${HTTP_PORT[$name]}" "$hash" || return 1
    done
}

look_for_blocks() {
    local reader blocks number hash sender proposer
    for reader in "${VALIDATORS[@]}"; do
        blocks=$(get_json "${HTTP_PORT[$reader]}" blocks/100 \
            | jq -r '.[] | .blockInfo // . | select(.blockNumber > 0) | "\(.blockNumber) \(.blockHash) \(.sender)"' 2> /dev/null) || continue
        while read -r number hash sender; do
            [[ -n "$hash" ]] || continue
            proposer=$(validator_of "$sender") || continue
            [[ -z "${FOUND[$proposer]:-}" ]] || continue
            if finalized_by_others "$proposer" "$hash"; then
                FOUND[$proposer]="block $number ($hash)"
                pass "a block of $proposer is finalized by the other two validators: ${FOUND[$proposer]}"
            fi
        done <<< "$blocks"
    done
}

check_done() {
    all_alive || return 0
    look_for_blocks
    if ((EACH_VALIDATOR == 1)); then
        ((${#FOUND[@]} == ${#VALIDATORS[@]}))
    else
        ((${#FOUND[@]} >= 1))
    fi
}

rm -rf "$DIR"
mkdir -p "$DIR"
index=0
for name in "${NAMES[@]}"; do
    prepare_node "$name"
    HTTP_PORT[$name]=$((PORT_BASE + index * 6 + 3))
    index=$((index + 1))
done

bootstrap_key_options
start_node "$NODE" "$DIR" bootstrap "$PORT_BASE" \
    --data-dir="$DIR/bootstrap" \
    --ceremony-master-mode --required-signatures "$REQUIRED_SIGNATURES" --heartbeat-disabled "${KEY_OPTIONS[@]}"
NODE_PID[bootstrap]=$(last_pid)
node_started bootstrap
BOOTSTRAP_ADDRESS=$(address_of "${HTTP_PORT[bootstrap]}")
echo "Bootstrap: $BOOTSTRAP_ADDRESS"

ROLE_OPTIONS=(--genesis-validator)
if ((REQUIRED_SIGNATURES == 0)); then
    ROLE_OPTIONS=()
fi
index=1
for name in "${VALIDATORS[@]}"; do
    validator_key_options "$name"
    start_node "$NODE" "$DIR" "$name" "$((PORT_BASE + index * 6))" \
        --data-dir="$DIR/$name" \
        --bootstrap="$BOOTSTRAP_ADDRESS" --required-signatures "$REQUIRED_SIGNATURES" \
        "${ROLE_OPTIONS[@]}" "${KEY_OPTIONS[@]}"
    NODE_PID[$name]=$(last_pid)
    index=$((index + 1))
done
for name in "${VALIDATORS[@]}"; do
    node_started "$name"
done

if ! wait_until all_running || ! all_alive; then
    give_up "the three validators did not go to the Running state"
fi
pass "the three validators are in the Running state"

if ! wait_until check_done || ! all_alive; then
    if ((EACH_VALIDATOR == 1)); then
        give_up "a block of each validator is finalized by the other two validators"
    fi
    give_up "a block of one validator is finalized by the other two validators"
fi

echo
echo "The check passed."
