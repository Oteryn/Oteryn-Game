replay_client() {
  local log=$1 captures=$2 row=$3 package=$4 case_name=$5 started=$SECONDS
  local status=FAIL capture_session= capture_digest= marker=
  local -a replay_args=()
  # The journey owns its failure verdict. A second result would invalidate
  # the evidence consumed by e2e_all's duplicate-scenario check.
  if grep -qF "e2e_all scenario=$row status=FAIL " "$log"; then
    return 1
  fi
  if [[ "$row" == W11.client ]]; then
    marker=$(sed -nE 's/^SEAM_EVIDENCE e2e_capture scenario=W11[.]client status=CAPTURED evidence=session=([0-9a-f-]{36}) sha256=([0-9a-f]{64})$/\1 \2/p' "$log")
    if [[ "$marker" =~ ^([0-9a-f-]{36})[[:space:]]([0-9a-f]{64})$ ]]; then
      capture_session=${BASH_REMATCH[1]}
      capture_digest=${BASH_REMATCH[2]}
    fi
    case_name="boss_encounter::e2e_w11::$case_name"
    replay_args=(-- --exact --ignored)
  fi
  # The live journey and the exact client replay must both reach their assertions.
  if [[ $(grep -cF "e2e_capture scenario=$row status=CAPTURED " "$log") == 1 ]] \
    && [[ "$row" != W11.client || ( -n "$capture_digest" && -s "$captures/w11-live.json" ) ]] \
    && W11_CAPTURE_SESSION="$capture_session" W11_CAPTURE_SHA256="$capture_digest" \
      E2E_ALL_CAPTURE_DIR="$captures" "${CARGO:-cargo}" test --locked -p "$package" --lib "$case_name" "${replay_args[@]}" \
      > "$captures/$row.replay.log" 2>&1 \
    && { [[ "$row" != W11.client ]] || grep -Fxq "test $case_name ... ok" "$captures/$row.replay.log"; } \
    && grep -qE '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$captures/$row.replay.log"; then
    status=PASS
  fi
  printf 'SEAM_EVIDENCE e2e_all scenario=%s status=%s seconds=%s.000 evidence=live-capture-replay\n' \
    "$row" "$status" "$((SECONDS - started))"
  [[ "$status" == PASS ]]
}

selected_client_replays() {
  local start length index row package case_name
  local batch=${OTERYN_E2E_ROW_BATCH:-0:15}
  if [[ $batch == all ]]; then
    start=0
    length=197
  elif [[ $batch =~ ^([0-9]{1,7}):([0-9]{1,7})$ ]]; then
    start=$((10#${BASH_REMATCH[1]}))
    length=$((10#${BASH_REMATCH[2]}))
  else
    return 0
  fi
  while read -r index row package case_name; do
    if (( index >= start && index - start < length )); then
      printf '%s %s %s\n' "$row" "$package" "$case_name"
    fi
  done <<'REPLAYS'
190 W04.client oteryn-client e2e_w04_replays_raid_schedule_state_and_refusal
192 W05c.client oteryn-client-ui w05c_rashid_payloads_replay_into_service_panel
193 W10.client oteryn-client-ui e2e_w10_replays_hazard_state_selection_and_locked_refusal
194 W11.client oteryn-client-ui e2e_w11_replays_taint_projection_and_lever_refusal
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
