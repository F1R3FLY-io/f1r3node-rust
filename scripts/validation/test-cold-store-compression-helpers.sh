#!/usr/bin/env bash
set -euo pipefail
ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
source "$ROOT/scripts/validation/cold-store-compression-helpers.sh"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK/bin" "$WORK/libs" "$WORK/out" "$WORK/run/keys"
cat > "$WORK/bin/ldd" <<'SH'
#!/usr/bin/env bash
cat "$DEPENDENCIES"
exit "${LDD_EXIT:-0}"
SH
chmod +x "$WORK/bin/ldd"
export PATH="$WORK/bin:$PATH" DEPENDENCIES="$WORK/ldd.txt"
for version in 1.1 3; do
    for library in ssl crypto; do
        printf 'library %s\n' "$version" > "$WORK/libs/lib$library.so.$version"
    done
    printf 'libssl.so.%s => %s/libs/libssl.so.%s (0x123)\nlibcrypto.so.%s => %s/libs/libcrypto.so.%s (0x123)\n' \
        "$version" "$WORK" "$version" "$version" "$WORK" "$version" > "$DEPENDENCIES"
    copy_openssl_libraries unused "$WORK/out"
    cmp "$WORK/libs/libssl.so.$version" "$WORK/out/libssl.so.$version"
    cmp "$WORK/libs/libcrypto.so.$version" "$WORK/out/libcrypto.so.$version"
done
printf 'libssl.so.3 => not found\n' > "$DEPENDENCIES"
if copy_openssl_libraries unused "$WORK/out" 2>/dev/null; then exit 1; fi
if LDD_EXIT=1 copy_openssl_libraries unused "$WORK/out" 2>/dev/null; then exit 1; fi
run="$WORK/run"
jq -n '{counter:[range(0;7)|tostring],lock:[range(0;3)|tostring],elapsed_seconds:12.5}' > "$run/keys/workload.json"
jq -n '{anchor:{blockInfo:{blockHash:"h",postStateHash:"r",blockNumber:12,isFinalized:true}},observations:[range(0;4)|
    {block:{blockHash:"h",postStateHash:"r",isFinalized:true}} +
    (if .==3 then {expr:[{ExprList:{data:[{ExprInt:{data:"7"}},{ExprInt:{data:"3"}},{ExprInt:{data:"3000"}}]}}]} else {} end)]}' > "$run/final-verification.json"
cp "$run/final-verification.json" "$run/joiner-verification.json"
cp "$run/final-verification.json" "$run/restart-verification.json"
for role in boot validator1 validator2 validator3 observer; do
    printf '{"Running":true,"OOMKilled":false,"ExitCode":0}\n' > "$run/final-$role-container-state.json"
    printf '0\n' > "$run/final-$role-restarts.json"
    if [[ "$role" != observer ]]; then printf '{"lastFinalizedBlockNumber":0}\n' > "$run/genesis-$role-status.json"; fi
    if [[ "$role" == validator* ]]; then
        printf '{"lastFinalizedBlockNumber":10}\n' > "$run/recovery-$role-status.json"
        printf '{"lastFinalizedBlockNumber":12}\n' > "$run/final-$role-status.json"
    fi
    if [[ "$role" != boot ]]; then printf '{"rows":4,"compressed_rows":2}\n' > "$run/$role-cold-inventory.json"; fi
done
write_cold_validation_report "$run" image > "$WORK/report.json"
jq -e '.counter_finalized==7 and .locks_finalized==3 and .finalized_state==[[7,3,3000]] and .elapsed_seconds==12.5 and .final_heights==[12,12,12]' "$WORK/report.json" >/dev/null
for mutation in 'del(.anchor.blockInfo.blockHash)' '.anchor.blockInfo.isFinalized=false' '.observations=.observations[1:]'; do
    jq "$mutation" "$run/final-verification.json" > "$run/joiner-verification.json"
    if write_cold_validation_report "$run" image > /dev/null 2>&1; then exit 1; fi
done
cp "$run/final-verification.json" "$run/joiner-verification.json"
printf '{"Running":true,"ExitCode":0}\n' > "$run/final-boot-container-state.json"
if write_cold_validation_report "$run" image > /dev/null 2>&1; then exit 1; fi
printf '{"Running":true,"OOMKilled":false,"ExitCode":0}\n' > "$run/final-boot-container-state.json"
printf '1\n' > "$run/final-boot-restarts.json"
if write_cold_validation_report "$run" image > /dev/null 2>&1; then exit 1; fi
printf '0\n' > "$run/final-boot-restarts.json"
printf '{"lastFinalizedBlockNumber":10}\n' > "$run/final-validator2-status.json"
if write_cold_validation_report "$run" image > /dev/null 2>&1; then exit 1; fi
printf '{"lastFinalizedBlockNumber":12}\n' > "$run/final-validator2-status.json"
rm "$run/final-observer-container-state.json"
if write_cold_validation_report "$run" image > /dev/null 2>&1; then exit 1; fi
printf 'Validation helpers: OpenSSL versions, dependency errors, measured reports, and health refusals passed.\n'
