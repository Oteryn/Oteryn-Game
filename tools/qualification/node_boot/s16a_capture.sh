#!/usr/bin/env bash
# Run the S16a client capture against a disposable PostgreSQL route.
set -euo pipefail
set +x
SECONDS=0
umask 077

: "${OTERYN_TEST_POSTGRES_ADMIN_URL:?S16a needs a disposable PostgreSQL admin route}"
: "${E2E_ALL_CAPTURE_DIR:?S16a needs a capture directory for this run}"

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$root"
test_name=gameplay_transport::monk_save::postgres_tests::oressa_confirmed_choice::oressa_confirmed_choice_relog_postgres
output="$(mktemp)"
trap 'rm -f -- "$output"' EXIT
shard="$(python3 tools/repository/check_dispatch_pg_shards.py 64 --test "$test_name" 2>"$output")" || {
    cat "$output" >&2
    exit 1
}
if ! OTERYN_DISPATCH_PG_SHARD="$shard" CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" \
    cargo +1.100.0 test --locked -p oteryn-gameplay-dispatch --all-features --lib \
        --config 'profile.dev.package.oteryn-gameplay-dispatch.debug=0' \
        "$test_name" -- --exact --nocapture >"$output" 2>&1; then
    tail -n 80 "$output" >&2
    exit 1
fi

verdict='SEAM_EVIDENCE e2e_capture scenario=S16a.client status=CAPTURED evidence=s16a-wire.bin'
[[ "$(grep -Fxc "$verdict" "$output")" == 1 ]]
grep -Eq '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$output"
test -s "$E2E_ALL_CAPTURE_DIR/s16a-wire.bin"
replay=tests::e2e_s16a::e2e_s16a_oressa_vocation_dialogue_replay
if ! cargo +1.100.0 test --locked -p oteryn-session --lib "$replay" -- --exact --nocapture >"$output" 2>&1; then
    cat "$output" >&2
    exit 1
fi
grep -Fxq "test $replay ... ok" "$output"
[[ "$(grep -Fxc 'S16A_REPLAY_COMPLETE sessions=2' "$output")" == 1 ]]
grep -Eq '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$output"
printf '%s\n' "$verdict"
printf 'SEAM_EVIDENCE e2e_all scenario=S16a.client status=PASS seconds=%s evidence=s16a-wire.bin\n' "$SECONDS"
