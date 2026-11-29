#!/usr/bin/env bash
# Run the named replay against the capture from this invocation.
set -uo pipefail
capture=${E2E_ALL_CAPTURE_DIR:?missing live C14 capture directory}
log=${1:?missing C14 replay log path}
node_log=${2:?missing C14 node log path}
run_id=${C14_RUN_ID:?missing current C14 invocation ID}
head=${C14_EXPECTED_HEAD:?missing current C14 head}
[[ "$head" == "$(git rev-parse HEAD)" ]] || exit 1
files=()
for name in c14-skill-before.bin c14-catalog-before.bin c14-skill-display.bin c14-spell-catalog.bin c14-spell-catalog-meta.txt; do
    file="$capture/$name"
    if [[ ! -s "$file" || -L "$file" ]]; then
        printf 'C14.client replay=FAIL missing-or-invalid-capture=%s\n' "$file" | tee "$log"
        exit 1
    fi
    files+=("$file")
done
seal=$(sha256sum -- "${files[@]}") || exit 1
digests=$(awk '{print $1}' <<< "$seal" | paste -sd ' ')
expected="SEAM_EVIDENCE C14_CLIENT_CAPTURE head=$head run=$run_id digests=$digests"
if ! record=$(grep '^SEAM_EVIDENCE C14_CLIENT_CAPTURE ' "$node_log") || [[ "$record" != "$expected" ]]; then
    printf 'C14.client replay=FAIL capture-does-not-match-live-node-log\n' | tee "$log"
    exit 1
fi
if ! mkdir -- "$capture/.c14-replay-claimed"; then
    printf 'C14.client replay=FAIL capture-already-replayed\n' | tee "$log"
    exit 1
fi
if "${CARGO:-cargo}" test --offline --locked -p oteryn-client-runtime --lib \
    e2e_c14::e2e_c14_replays_progression_and_automatic_learning -- --ignored --exact 2>&1 | tee "$log" \
    && grep -Eq '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$log" \
    && [[ "$(sha256sum -- "${files[@]}")" == "$seal" ]]; then
    printf 'C14.client replay=PASS capture=%s replay_log=%s\n' "$capture" "$log"
else
    printf 'C14.client replay=FAIL capture=%s replay_log=%s\n' "$capture" "$log"
    exit 1
fi
