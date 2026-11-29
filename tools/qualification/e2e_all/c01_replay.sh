# Sourced by the C01 and aggregate qualification runners.
run_c01_replay() {
    "${CARGO:-cargo}" test --locked -p oteryn-client --lib play::e2e_c01::replay_c01_native_combat \
        -- --exact --ignored --nocapture 2>&1 | tee "$1" || return
    [[ $(grep -c '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$1") == 1 ]] || return
    [[ $(grep -c '^C01_SHIPPED_REPLAY_PASS$' "$1") == 1 ]] || return
}
