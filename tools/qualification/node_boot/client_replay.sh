replay_w01b_client() {
  local log=$1 captures=$2 started=$SECONDS
  local row=W01b.client status=FAIL marker frames_sha expected_sha
  local -a markers
  mapfile -t markers < <(grep -F "e2e_capture scenario=$row status=CAPTURED " "$log")
  if grep -qF "e2e_all scenario=$row status=FAIL " "$log"; then
    return 1
  fi
  marker=${markers[0]:-}
  if [[ ${#markers[@]} == 1 && $marker =~ frames_sha256=([0-9a-f]{64})[[:space:]]expected_sha256=([0-9a-f]{64})$ ]]; then
    frames_sha=${BASH_REMATCH[1]}
    expected_sha=${BASH_REMATCH[2]}
    if (
      cd "$captures" &&
        printf '%s  %s\n' "$frames_sha" w01b-server-frames.bin "$expected_sha" w01b-expected.txt |
          sha256sum --check --status
    ) && E2E_ALL_CAPTURE_DIR="$captures" "${CARGO:-cargo}" test --locked -p oteryn-session --lib \
        tests::e2e_w01b::e2e_w01b_rat_kill_and_respawn_replay -- --exact --ignored \
        > "$captures/$row.replay.log" 2>&1 \
      && grep -qE '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$captures/$row.replay.log"; then
      status=PASS
    fi
  fi
  printf 'SEAM_EVIDENCE e2e_all scenario=%s status=%s seconds=%s.000 evidence=live-capture-replay\n' \
    "$row" "$status" "$((SECONDS - started))"
  [[ "$status" == PASS ]]
}
