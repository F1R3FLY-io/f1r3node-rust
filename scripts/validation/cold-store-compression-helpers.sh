#!/usr/bin/env bash

copy_openssl_libraries() {
    local binary="$1" destination="$2" dependencies library
    if ! dependencies=$(ldd "$binary"); then
        printf 'Cannot inspect validation binary dependencies.\n' >&2
        return 1
    fi
    if grep -Fq '=> not found' <<<"$dependencies"; then
        printf 'Validation binary has unresolved runtime dependencies.\n' >&2
        return 1
    fi
    while IFS= read -r library; do
        [[ "$library" == /* && -f "$library" ]] || return 1
        cp -L "$library" "$destination/" || return 1
    done < <(awk '$1 ~ /^lib(ssl|crypto)\.so(\.[0-9]+)*$/ && $2 == "=>" {print $3}' <<<"$dependencies")
}

write_cold_validation_report() {
    local run="$1" image="$2"
    jq -n --arg run "$run" --arg image "$image" \
        --slurpfile workload "$run/keys/workload.json" \
        --slurpfile final "$run/final-verification.json" \
        --slurpfile joiner "$run/joiner-verification.json" \
        --slurpfile restart "$run/restart-verification.json" \
        --slurpfile health <(jq -s . "$run"/final-*-container-state.json) \
        --slurpfile restarts <(jq -s . "$run"/final-*-restarts.json) \
        --slurpfile genesis <(jq -s . "$run"/genesis-*-status.json) \
        --slurpfile before <(jq -s . "$run"/recovery-validator*-status.json) \
        --slurpfile after <(jq -s . "$run"/final-validator*-status.json) \
        --slurpfile inventory <(jq -s . "$run"/*-cold-inventory.json) '
        def state($v): [$v.observations[] | select(has("expr")) | .expr[0].ExprList.data | map(.ExprInt.data | tonumber)];
        def nonempty_hash: type=="string" and length>0;
        def height: type=="number" and .>=0;
        def agreed($v): ($v.observations|length)==4 and $v.anchor.blockInfo.isFinalized==true
            and ($v.anchor.blockInfo.blockHash|nonempty_hash) and ($v.anchor.blockInfo.postStateHash|nonempty_hash)
            and all($v.observations[]; .block.isFinalized==true
            and .block.blockHash==$v.anchor.blockInfo.blockHash and .block.postStateHash==$v.anchor.blockInfo.postStateHash);
        ($workload[0].counter | unique | length) as $counter |
        ($workload[0].lock | unique | length) as $locks |
        {schema:"cold-store-live-validation/v2",run:$run,image:$image,
         genesis_heights:[$genesis[0][].lastFinalizedBlockNumber],
         genesis:(($genesis[0]|length)==4 and all($genesis[0][];.lastFinalizedBlockNumber|height)),
         counter_finalized:$counter,locks_finalized:$locks,elapsed_seconds:$workload[0].elapsed_seconds,
         finalized_height:$final[0].anchor.blockInfo.blockNumber,
         finalized_state:state($final[0]),
         common_finalized_state:(agreed($final[0]) and state($final[0])==[[$counter,$locks,($locks*1000)]]),
         restart_write_disabled:(agreed($restart[0]) and state($restart[0])==state($final[0])),
         late_joiner:(agreed($joiner[0]) and state($joiner[0])==state($final[0])),
         recovery_heights:[$before[0][].lastFinalizedBlockNumber],
         final_heights:[$after[0][].lastFinalizedBlockNumber],
         continued_finalization:([$after[0][].lastFinalizedBlockNumber] as $a |
             [$before[0][].lastFinalizedBlockNumber] as $b |
             ($a|length)==3 and ($b|length)==3 and all($a[];height) and all($b[];height) and all(range(0;3);$a[.]>$b[.])),
         oom:any($health[0][];.OOMKilled),automatic_restarts:($restarts[0]|add),
         healthy:(($health[0]|length)==5 and ($restarts[0]|length)==5 and all($health[0][];.Running==true and .OOMKilled==false and .ExitCode==0)),
         physical_inventory:$inventory[0]}
        | if (.genesis and (.physical_inventory|length)==4 and .counter_finalized>0 and .locks_finalized>0 and .common_finalized_state and .restart_write_disabled
              and .late_joiner and .continued_finalization and .healthy and (.oom|not) and .automatic_restarts==0)
          then . else error("validation observations failed") end'
}
