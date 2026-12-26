#!/usr/bin/env bash
set -euo pipefail
umask 077
if [[ $# != 4 || ! $1 =~ ^(preflight|smoke|run)$ || ! $2 =~ ^(subprocess|docker)$ ]]; then
    echo 'Usage: run-replay-pressure.sh preflight|smoke|run subprocess|docker SUITE_REPOSITORY NEW_OUTPUT_DIRECTORY' >&2
    exit 2
fi
mode=$1
provider=$2
suite=$(cd "$3" && pwd -P)
mkdir "$4"
out=$(cd "$4" && pwd -P)
cd "$(dirname "$0")/../.."
stage=preflight
role=pair
result=0
trap '
    result=$?
    if (( result != 0 )) && [[ ! -s "$out/status.json" ]]; then
        printf "{\"outcome\":\"blocked\",\"stage\":\"%s\",\"role\":\"%s\",\"exit\":%d,\"closes_issue_24\":false}\n" "$stage" "$role" "$result" >"$out/status.json"
    fi
' EXIT
digest() { shasum -a 256 "$1" | cut -d' ' -f1; }
candidate=$(git rev-parse --verify "${CANDIDATE_REF:-ca-canary}^{commit}")
baseline=$(git rev-parse --verify "${BASELINE_REF:-origin/master}^{commit}")
revision=407bf1ed5da795ffe20b4031a8a6f49fcdedc58b
git merge-base --is-ancestor 9593b72777 "$candidate"
git merge-base --is-ancestor 98234aa61e "$candidate"
git merge-base --is-ancestor 97bd8eb454 "$baseline"
cargo build --release --locked -p casper-soak --bin casper-replay-pressure
bin="$out/casper-replay-pressure"
cp "${CARGO_TARGET_DIR:-target}/release/casper-replay-pressure" "$bin"
"$bin" identity >"$out/identity.json"
mkdir "$out/suite" "$out/records"
git -C "$suite" archive "$revision" | tar -xf - -C "$out/suite"
stock="$out/suite/conf/rust.conf"
"$bin" overlay --pending-opt-in --suite-conf "$stock" --output "$out/overlay" >"$out/config.json"
"$bin" overlay --pending-opt-in --suite-conf "$out/suite/conf/standalone-dev.conf" --output "$out/standalone" >"$out/standalone.json"
grep -q CAPACITY_EVIDENCE_DIR "$out/suite/integration-tests/test/infra/capacity_evidence.py"
pytest=${PYTEST_BIN:-"$suite/.venv/bin/pytest"}
[[ -x "$pytest" ]] || { echo "Set PYTEST_BIN to the pytest executable for the pinned suite" >&2; exit 2; }
pytest=$(realpath "$pytest")
cmp "$suite/poetry.lock" "$out/suite/poetry.lock"
jq -n --arg provider "$provider" --arg candidate "$candidate" --arg baseline "$baseline" \
    --arg suite "$revision" --arg host "$(uname -sm)" --arg mode "$mode" \
    '{mode:$mode,provider:$provider,candidate:$candidate,baseline:$baseline,suite:$suite,platform:$host}' >"$out/pins.json"
testfile=integration-tests/test/tests/custom/test_capacity.py
for key in ${!CAPACITY_@}; do unset "$key"; done
unset PYTEST_ADDOPTS F1R3FLY_NODE_IMAGE RUST_LOG
export PYTHONHASHSEED=0
for protocol in 7 1; do
    (cd "$out/suite" && CAPACITY_WORKLOAD=mix "$pytest" --collect-only -q "$testfile" --provider="$provider" --protocol-version="$protocol" >"$out/collect-$protocol.log")
    grep -q test_capacity_ramp "$out/collect-$protocol.log"
done
if [[ $mode == preflight ]]; then
    cat "$out/pins.json"
    exit 0
fi
extract_image() (
    container=$(docker create "$1")
    trap 'docker rm "$container" >/dev/null' EXIT
    for binary in node deploy-queue; do docker cp "$container:/opt/docker/bin/$binary" "$2/$binary"; done
)
for role in candidate baseline; do
    ref=${!role}
    dir="$out/$role"
    mkdir "$dir"
    git show "$ref:node/src/main/resources/defaults.conf" >"$dir/defaults.conf"
    image=""
    if [[ $provider == subprocess ]]; then
        mkdir "$dir/src"
        git archive "$ref" | tar -xf - -C "$dir/src"
        (cd "$dir/src" && cargo build --locked --release --target-dir "$dir/build" --bin node --bin deploy-queue)
        cp "$dir/build/release/"{node,deploy-queue} "$dir/"
    else
        image=${CANDIDATE_IMAGE:-}
        if [[ $role == baseline ]]; then image=${BASELINE_IMAGE:-}; fi
        [[ "$image" =~ @sha256:[a-f0-9]{64}$ ]] || { echo "Missing pinned image for $role" >&2; exit 2; }
        extract_image "$image" "$dir"
    fi
    conf="$stock"
    if [[ $role == candidate ]]; then conf="$out/overlay/rust.conf"; fi
    jq -n --arg ref "$ref" --arg node "$(digest "$dir/node")" --arg queue "$(digest "$dir/deploy-queue")" \
        --arg image "$image" --arg conf "$(digest "$conf")" --arg defaults "$(digest "$dir/defaults.conf")" \
        '{node_revision:$ref,node_binary_sha256:$node,deploy_queue_binary_sha256:$queue,configuration_sha256:$conf,
          defaults_conf_sha256:$defaults,image_digest:(if $image=="" then null else ($image|split("@sha256:")[1]) end),image:$image}' >"$dir/pin.json"
done
plan="$out/plan.json"
jq -n --slurpfile own "$out/identity.json" --slurpfile c "$out/candidate/pin.json" --slurpfile b "$out/baseline/pin.json" \
    --arg suite "$revision" --arg provider "$provider" --arg stock "$(digest "$stock")" --arg id "$(basename "$out")" \
    '{schema_version:1,profile_id:"replay-pressure",run_id:$id,provider:$provider,seed:"0",
      profile_digest:$own[0].profile_digest,profile_binary_digest:$own[0].executable_sha256,source_digests:$own[0].source_digests,
      suite:{revision:$suite,stock_conf_sha256:$stock},roles:{candidate:($c[0]+{casper_protocol_version:"7",accounting_authority_version:"8"}),baseline:$b[0]},
      nodes:{validators:["validator1","validator2","validator3","validator4"],boot:"boot",readonly:"readonly"},
      workload:{test:"test_capacity_ramp",workload:"mix",resubmit:"1",contracts:"16",senders:"32",
        mix:"light:4,compute:2,data:2,heavy:1,transfer:2,install:1,call:2,contention:1,nonce:1",
        kinds:({light:100000,compute:500000,data:1000000,heavy:3000000,transfer:1000000,install:1000000,call:1000000,contention:100000,nonce:100000}
        |to_entries|map({kind:.key,phlo_limit:(.value|tostring),phlo_price:"1"}))},
      shard_policies:{candidate:{max_phlo_limit:"5845811",min_phlo_price:"1"},baseline:{max_phlo_limit:"20000000",min_phlo_price:"1"}},
      ramp:{rates:["1","2","3","4","6","8"],step_seconds:"600"},fixed:{warmup_seconds:"600",measured_seconds:"3600",drain_seconds:"600"},
      scaling:{step_seconds:"900"}}' >"$plan"
rate_args=()
for stage in smoke ramp fixed scaling; do
    for role in candidate baseline; do
        dir="$out/$role"
        session="$dir/$stage"
        protocol=1
        if [[ $role == candidate ]]; then protocol=7; fi
        image_args=()
        if [[ $provider == docker ]]; then image_args=(--image "$(jq -r .image "$dir/pin.json")"); fi
        "$bin" adapter --plan "$plan" --role "$role" --stage "$stage" "${rate_args[@]}" "${image_args[@]}" \
            --suite-conf "$stock" --node-binary "$dir/node" --deploy-queue-binary "$dir/deploy-queue" \
            --defaults-conf "$dir/defaults.conf" --output "$session"
        mkdir "$session/suite"
        git -C "$suite" archive "$revision" | tar -xf - -C "$session/suite"
        cp "$session/rust.conf" "$session/suite/conf/rust.conf"
        if [[ $role == candidate ]]; then
            cp "$out/standalone/rust.conf" "$session/suite/conf/standalone-dev.conf"
        fi
        (
            cd "$session/suite"
            while IFS= read -r setting; do export "${setting?}"; done < <(jq -r 'to_entries[] | .key+"="+.value' "$session/env.json")
            export CAPACITY_EVIDENCE_DIR="$session/evidence" CAPACITY_OUT="$session/capacity.jsonl"
            pytest_exit=0
            "$pytest" "$testfile" --provider="$provider" --protocol-version="$protocol" -v --tb=short --timeout=9000 \
                --rss-ceiling-mb="${SOAK_RSS_CEILING_MB:-45056}" --host-free-floor-mb="${SOAK_HOST_FREE_FLOOR_MB:-8192}" || pytest_exit=$?
            printf '%s\n' "$pytest_exit" >"$session/pytest.exit"
        ) >"$session/pytest.log" 2>&1
        cmp "$session/rust.conf" "$session/suite/conf/rust.conf"
        (cd "$session" && find evidence -type f -exec shasum -a 256 {} + && shasum -a 256 adapter.json env.json rust.conf pytest.exit && find . -maxdepth 1 -name "*.jsonl" -exec shasum -a 256 {} +) >"$session/raw.sha256"
        "$bin" capture --plan "$plan" --session "$session" --output "$out/records/$role-$stage" | tee "$session/result.json"
    done
    if [[ $mode == smoke ]]; then
        jq -n '{outcome:"setup_passed",closes_issue_24:false}' >"$out/status.json"
        exit 0
    fi
    if [[ $stage == ramp ]]; then
        jq -s 'map(.sustained) | min' "$out"/{candidate,baseline}/ramp/result.json >"$out/shared-rate"
        if [[ $(cat "$out/shared-rate") == null ]]; then break; fi
        rate_args=(--rate "$(cat "$out/shared-rate")")
    fi
done
stage=classify
role=pair
for index in "$out"/records/*/index.json; do
    jq --arg prefix "$(basename "$(dirname "$index")")/" '.records[] | .path = ($prefix + .path)' "$index"
done | jq -s '{records:.}' >"$out/records/observations.json"
code=0
"$bin" run --plan "$plan" --artifacts "$out/records" --output "$out/result" >"$out/report.json" || code=$?
jq -e '.outcome' "$out/report.json" >/dev/null
jq '{outcome,candidate_qualification,shared_rate,scaling:(.scaling|{verdict,flagged,review_required,candidate:.candidate.slope,baseline:.baseline.slope})}' "$out/report.json" >"$out/status.json"
cat "$out/status.json"
exit "$code"
