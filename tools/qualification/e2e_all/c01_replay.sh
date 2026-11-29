# Sourced by the C01 and aggregate qualification runners.
run_c01_replay() {
    local output=$1 captures=$2 node_log=$3
    local -a admissions=()
    mapfile -t admissions < <(sed -n 's/^SEAM_EVIDENCE C01_CAPTURE_ADMISSION //p' "$node_log")
    if (( ${#admissions[@]} != 1 )) || [[ ! ${admissions[0]} =~ ^[0-9a-f]{32}\ [0-9a-f]{32}$ ]]; then
        printf 'C01 requires one live capture admission in %s\n' "$node_log" >&2
        return 1
    fi
    E2E_ALL_CAPTURE_DIR="$captures" OTERYN_C01_ADMISSION="${admissions[0]}" \
        "${CARGO:-cargo}" test --locked -p oteryn-client --features bevy-shell --lib play::e2e_c01::replay_c01_native_combat \
        -- --exact --ignored --nocapture 2>&1 | tee "$output" || return
    [[ $(grep -c '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$output") == 1 ]] || return
    [[ $(grep -c '^C01_SHIPPED_REPLAY_PASS$' "$output") == 1 ]] || return
}
