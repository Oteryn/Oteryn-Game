#!/usr/bin/env bash
# Replay this invocation's W02 capture through the shipped client session loop.
set -euo pipefail

node_log=$1
capture_dir=$2
replay_log=$3
cargo_command=${CARGO:-cargo}
name=e2e_w02_replays_cooldowns_and_lever_reply
marker=$(awk '
    $1 == "SEAM_EVIDENCE" && $2 == "e2e_capture" && $3 == "scenario=W02.client" && $4 == "status=CAPTURED" {
        if (NF != 6 || $5 !~ /^evidence=session=[[:xdigit:]-]+$/ || $6 !~ /^sha256=[[:xdigit:]]+$/) exit 1
        sub(/^evidence=session=/, "", $5)
        sub(/^sha256=/, "", $6)
        print $5, $6
        count++
    }
    END { if (count != 1) exit 1 }
' "$node_log")
read -r W02_CAPTURE_SESSION W02_CAPTURE_SHA256 <<< "$marker"
[[ "$W02_CAPTURE_SESSION" =~ ^[0-9a-f-]{36}$ && "$W02_CAPTURE_SHA256" =~ ^[0-9a-f]{64}$ ]]
export W02_CAPTURE_SESSION W02_CAPTURE_SHA256 E2E_ALL_CAPTURE_DIR="$capture_dir"

args=(-p oteryn-client --lib)
listing=$("$cargo_command" test --offline --locked "${args[@]}" -- --list --ignored)
test_path=$(awk -v name="$name" '$1 ~ ("::" name ":$") && $2 == "test" {
    sub(/:$/, "", $1); print $1; count++
} END { if (count != 1) exit 1 }' <<< "$listing")
"$cargo_command" test --offline --locked "${args[@]}" -- "$test_path" --exact --ignored 2>&1 |
    tee "$replay_log"
[[ $(grep -Fxc "test $test_path ... ok" "$replay_log") == 1 ]]
grep -Eq '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$replay_log"
