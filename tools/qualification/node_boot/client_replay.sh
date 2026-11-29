replay_client() {
  local log=$1 captures=$2 row=$3 package=$4 case_name=$5 started=$SECONDS
  local status=FAIL
  local -a replay_args=()
  # The journey owns its failure verdict. A second result would invalidate
  # the evidence consumed by e2e_all's duplicate-scenario check.
  if grep -qF "e2e_all scenario=$row status=FAIL " "$log"; then
    return 1
  fi
  # W05a binds the replay manifest to this journey's session and sequence.
  if [[ "$row" == W05a.client ]]; then
    local manifest="$captures/$row/w05a-expected.txt" binding=''
    local snapshot_hash frame_hash
    snapshot_hash=$(sha256sum -- "$captures/$row/w05a-snapshot.bin" 2>/dev/null) || snapshot_hash=''
    frame_hash=$(sha256sum -- "$captures/$row/w05a-countdown.bin" 2>/dev/null) || frame_hash=''
    if [[ -n "$snapshot_hash" && -n "$frame_hash" && -f "$manifest" ]] &&
      grep -Fxq "snapshot_sha256=${snapshot_hash%% *}" "$manifest" &&
      grep -Fxq "frame_sha256=${frame_hash%% *}" "$manifest"; then
      binding=$(tr '\n' ';' < "$manifest")
    fi
    if [[ -z "${binding:-}" ]] ||
      ! grep -Fxq "SEAM_EVIDENCE e2e_capture scenario=$row status=CAPTURED evidence=$binding" "$log"; then
      printf 'SEAM_EVIDENCE e2e_all scenario=%s status=FAIL seconds=%s.000 evidence=capture-binding-missing\n' \
        "$row" "$((SECONDS - started))"
      return 1
    fi
    case_name="tests::e2e_w05a::$case_name"
    replay_args=(-- --ignored --exact)
  fi
  # The live journey and the exact client replay must both reach their assertions.
  if [[ $(grep -cF "e2e_capture scenario=$row status=CAPTURED " "$log") == 1 ]] \
    && E2E_ALL_CAPTURE_DIR="$captures" "${CARGO:-cargo}" test --locked -p "$package" --lib "$case_name" "${replay_args[@]}" \
      > "$captures/$row.replay.log" 2>&1 \
    && grep -qE '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$captures/$row.replay.log"; then
    status=PASS
  fi
  printf 'SEAM_EVIDENCE e2e_all scenario=%s status=%s seconds=%s.000 evidence=live-capture-replay\n' \
    "$row" "$status" "$((SECONDS - started))"
  [[ "$status" == PASS ]]
}

selected_client_replays() {
  local start length index row package case_name
  local LC_ALL=C
  local batch=${OTERYN_E2E_ROW_BATCH-0:15}
  if [[ $batch == all ]]; then
    start=0
    length=197
  elif [[ $batch =~ ^[+]?0*([0-9]+):[+]?0*([0-9]+)$ ]]; then
    start=${BASH_REMATCH[1]}
    length=${BASH_REMATCH[2]}
    # Every registered index is below 197. Decide membership without converting
    # a potentially large unsigned Rust usize to signed Bash arithmetic.
    if (( ${#start} > 3 )); then
      return 0
    fi
    # Node boot runs the 64-bit Game binary. Reject lengths outside Rust usize.
    if (( ${#length} > 20 )) ||
      { (( ${#length} == 20 )) && [[ $length > 18446744073709551615 ]]; }; then
      return 0
    fi
    if (( ${#length} > 3 )); then
      length=197
    fi
    start=$((10#$start))
    length=$((10#$length))
  else
    return 0
  fi
  while read -r index row package case_name; do
    if (( index >= start && index - start < length )) ||
      { [[ "$row" == W05a.client ]] && (( start <= 23 && 23 - start < length )); }; then
      printf '%s %s %s\n' "$row" "$package" "$case_name"
    fi
  done <<'REPLAYS'
190 W04.client oteryn-client e2e_w04_replays_raid_schedule_state_and_refusal
191 W05a.client oteryn-session e2e_w05a_countdown_delta_replay
192 W05c.client oteryn-client-ui w05c_rashid_payloads_replay_into_service_panel
193 W10.client oteryn-client-ui e2e_w10_replays_hazard_state_selection_and_locked_refusal
196 W13.client oteryn-client-ui e2e_w13_replays_daily_boost_selection_and_refusal
REPLAYS
}

node_boot_client_replays() {
  local log=$1 row package case_name result=0
  while read -r row package case_name; do
    replay_client "$log" "$E2E_ALL_CAPTURE_DIR" "$row" "$package" "$case_name" || result=1
  done < <(selected_client_replays)
  return "$result"
}
