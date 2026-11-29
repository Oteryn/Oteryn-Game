#!/usr/bin/env bash
# Run the named replay against the capture from this invocation.
set -uo pipefail
capture=${E2E_ALL_CAPTURE_DIR:?missing live C14 capture directory}
log=${1:?missing C14 replay log path}
node_log=${2:?missing C14 node log path}
files=()
for name in c14-skill-display.bin c14-spell-catalog.bin c14-spell-catalog-meta.txt; do
    file="$capture/$name"
    if [[ ! -s "$file" || -L "$file" ]]; then
        printf 'C14.client replay=FAIL missing-or-invalid-capture=%s\n' "$file" | tee "$log"
        exit 1
    fi
    files+=("$file")
done
seal=$(sha256sum -- "${files[@]}") || exit 1
readarray -t digests <<< "$seal"
expected="SEAM_EVIDENCE C14_CLIENT_CAPTURE skill_sha256=${digests[0]%% *} catalog_sha256=${digests[1]%% *} meta_sha256=${digests[2]%% *}"
if ! record=$(grep '^SEAM_EVIDENCE C14_CLIENT_CAPTURE ' "$node_log") || [[ "$record" != "$expected" ]]; then
    printf 'C14.client replay=FAIL capture-does-not-match-live-node-log\n' | tee "$log"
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
