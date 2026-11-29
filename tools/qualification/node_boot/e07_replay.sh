#!/usr/bin/env bash
# Sourced by node boot and its Cloud wrapper.
# Match the row selector's decimal usize range, including leading zeros and +.
e07_selected() {
  python3 - "${OTERYN_E2E_ROW_BATCH:-}" <<'PYTHON'
import re
import struct
import sys

batch = sys.argv[1]
if batch == "all":
    sys.exit(0)
parts = batch.split(":")
if len(parts) != 2 or any(not re.fullmatch(r"\+?[0-9]+", part) for part in parts):
    sys.exit(1)
limit = (1 << (8 * struct.calcsize("P"))) - 1
numbers = [part.lstrip("+").lstrip("0") or "0" for part in parts]
if any(len(number) > len(str(limit)) for number in numbers):
    sys.exit(1)
start, length = map(int, numbers)
sys.exit(not (start <= limit and length <= limit and start <= 151 < start + length))
PYTHON
}

e07_replay() {
  local capture_dir=$1 node_log=$2 replay_log=$3 binding
  local test_name=bevy_shell::game_ui::stash::tests::e07::e07_real_server_payloads_replay_into_stash_panel
  binding=$(sed -nE 's/^SEAM_EVIDENCE e2e_capture scenario=E07[.]client status=CAPTURED evidence=(session=[[:xdigit:]-]+ sequences=[0-9,]+ commands=[0-9,]+ relog=[[:xdigit:]-]+:[0-9]+:[0-9]+ digest=[[:xdigit:]]{64}) .*/\1/p' "$node_log")
  if ! grep -q '^SEAM_EVIDENCE e2e_all scenario=E07[.]client status=FAIL ' "$node_log" &&
    [[ -n "$binding" && $(grep -c '^SEAM_EVIDENCE e2e_capture scenario=E07[.]client status=CAPTURED ' "$node_log") == 1 ]] &&
    E2E_ALL_CAPTURE_DIR="$capture_dir" NODE_BOOT_E07_CAPTURE_BINDING="$binding" \
      cargo +1.100.0 test --locked -p oteryn-client --features bevy-shell --lib "$test_name" -- --ignored --exact --nocapture > "$replay_log" 2>&1 &&
    grep -Eq '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$replay_log" &&
    grep -Fxq "test $test_name ... ok" "$replay_log"; then
    printf 'SEAM_EVIDENCE e2e_all scenario=E07.client status=PASS evidence=live_stash_and_client_replay capture=%s replay=%s\n' "$capture_dir" "$replay_log"
  else
    printf 'SEAM_EVIDENCE e2e_all scenario=E07.client status=FAIL evidence=fresh_capture_or_client_replay_failed capture=%s replay=%s\n' "$capture_dir" "$replay_log"
    return 1
  fi
}
