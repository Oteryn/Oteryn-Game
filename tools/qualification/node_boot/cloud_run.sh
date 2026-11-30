#!/usr/bin/env bash
set +x
umask 077

blocked() {
  printf 'CLOUD_RUN=BLOCKED reason=%s\n' "$1"
  exit 2
}

select_work_parent() {
  local candidate parent ancestor owner
  for candidate in "$@"; do
    [[ -n "$candidate" ]] || continue
    parent="$(realpath -e -- "$candidate" 2>/dev/null)" || continue
    [[ -d "$parent" && -w "$parent" && -x "$parent" && "$parent" != /srv && "$parent" != /srv/* ]] || continue
    ancestor="$parent"
    while :; do
      owner="$(stat -c %u -- "$ancestor")" || break
      [[ "$owner" == 0 || "$owner" == "$EUID" ]] || break
      if [[ "$ancestor" == / ]]; then
        printf '%s\n' "$parent"
        return 0
      fi
      ancestor="${ancestor%/*}"
      ancestor="${ancestor:-/}"
    done
  done
  return 1
}

summarize() {
  local log=$1 group=$2 seconds=${3:-0} status=${4:-0} result rows row
  result=$(awk '/^NODE_BOOT_RESULT=(NODE_BOOT_[A-Z0-9_]+|BLOCKED)([[:space:]]|$)/ {
    sub(/^NODE_BOOT_RESULT=/, "", $1)
    result = $1
  } END { print result }' < "$log") || return 1
  # A recursive basic pass can succeed before the outer run exits without a result.
  if [[ -z "$result" || ( "$status" != 0 && "$result" == NODE_BOOT_PASS ) ]]; then
    result=NODE_BOOT_FAIL
  fi

  rows=$(awk '
    $1 == "SEAM_EVIDENCE" && $2 == "e2e_all" &&
      $3 ~ /^scenario=[[:alnum:]_.-]+\.full$/ && $4 ~ /^status=(PASS|FAIL)$/ {
      row = $3
      sub(/^scenario=/, "", row)
      sub(/\.full$/, "", row)
      verdict = substr($4, 8)
      cause = evidence = ""
      for (i = 5; i <= NF; i++) {
        if ($i ~ /^cause=/) cause = substr($i, 7)
        if ($i ~ /^evidence=/) evidence = substr($i, 10)
      }
      reason = (cause != "" ? cause : evidence)
      if (tolower(reason) ~ /password|postgres:\/\/|postgresql:\/\/|secret|token|key=/) reason = ""
      gsub(/\|/, "_", reason)
      if (row == "C20c") {
        c20c_full_count++
        c20c_full = verdict
        c20c_full_reason = reason
      } else printf "%s|%s|%s\n", row, verdict, reason
    }
    $1 == "SEAM_EVIDENCE" && $3 ~ /^scenario=[[:alnum:]_.-]+\.client$/ {
      row = substr($3, 10)
      if (($2 == "e2e_all" || $2 == "e2e_server" || $2 == "e2e_capture") &&
          $4 ~ /^status=/ && !(row in seen)) {
        seen[row] = 1
        order[++total] = row
      }
      if ($2 == "e2e_server" && $4 == "status=FAIL") server_failed[row] = 1
      if ($2 == "e2e_all" && $4 ~ /^status=(PASS|FAIL)$/ && $5 ~ /^seconds=/ &&
          $6 ~ /^evidence=replay:[[:alnum:]_]+$/) {
        count[row]++
        status[row] = substr($4, 8)
        client_reason[row] = ($7 ~ /^cause=(capture-missing|capture-stale|replay-not-run|replay-failed|server-failed)$/ ? substr($7, 7) : "")
      }
    }
    END {
      if (c20c_full_count > 0) {
        client = "C20c.client"
        if (c20c_full_count != 1) print "C20c.full|FAIL|ambiguous-full-verdict"
        else if (c20c_full != "PASS") printf "C20c.full|FAIL|%s\n", c20c_full_reason
        else if (server_failed[client] || count[client] != 1 || status[client] != "PASS")
          print "C20c.full|FAIL|paired-client-replay-failed"
        else print "C20c.full|PASS|"
      }
      for (i = 1; i <= total; i++) {
        row = order[i]
        if (server_failed[row]) printf "%s|FAIL|server-failed\n", row
        else if (count[row] == 1) printf "%s|%s|%s\n", row, status[row], client_reason[row]
        else printf "%s|FAIL|replay-not-run\n", row
      }
    }' < "$log") || return 1

  grep -aE '^NODE_BOOT_PORTS ([A-Z_]+=[0-9]+ ?)+$' "$log" | sort -u || true

  if [[ "$result" == NODE_BOOT_PASS ]] && grep -qE '^[^|]+\.(client|full)\|FAIL\|' <<< "$rows"; then
    result=NODE_BOOT_FAIL
  fi
  printf 'CLOUD_RUN group=%s result=%s seconds=%s\nROWS-BEGIN\n' "$group" "$result" "$seconds"
  [[ -z "$rows" ]] || printf '%s\n' "$rows"
  printf 'ROWS-END\n'

  while IFS= read -r row; do
    grep -aFw -- "$row" "$log" | grep -Ei 'GAP|Error|refus|DIAG' \
      | grep -vEi 'password|postgres://|postgresql://|secret|token|key=' | head -n 6
  done < <(awk -F '|' '$2 == "FAIL" && !seen[$1]++ { print $1 }' <<< "$rows")
}

selected_imbuement_replay() {
  [[ "$1" == rows ]] || return 1
  local batch=${OTERYN_E2E_ROW_BATCH-0:15} first length
  [[ "$batch" != all ]] || return 0
  [[ "$batch" =~ ^[+]?0*([0-9]{1,3}):[+]?0*([0-9]+)$ ]] || return 1
  first=$((10#${BASH_REMATCH[1]}))
  length=${BASH_REMATCH[2]}
  local imbuement_row=177 # client_phases/world.rs, P21.client
  (( first <= imbuement_row )) || return 1
  # A four-digit length already includes this row. Leave range validation to the harness.
  [[ ${#length} -ge 4 ]] || (( imbuement_row - first < 10#$length ))
}

p21_capture_matches() {
  local log=$1 root=$2 expected window_hash refused_hash picker_hash
  [[ -s "$root/p21-expected.txt" && -s "$root/p21-window.bin" && -s "$root/p21-refused.bin" && -s "$root/p21-picker.bin" ]] || return 1
  local binding="^session=[0-9a-f-]{36};window_sequence=[1-9][0-9]*;refused_sequence=[1-9][0-9]*;"
  expected=$(tr '\n' ';' <"$root/p21-expected.txt") || return 1
  [[ "$expected" =~ $binding ]] || return 1
  [[ $(grep -Fc 'SEAM_EVIDENCE e2e_capture scenario=P21.client status=CAPTURED ' "$log") == 1 ]] || return 1
  grep -Fqx "SEAM_EVIDENCE e2e_capture scenario=P21.client status=CAPTURED evidence=$expected" "$log" || return 1
  window_hash=$(sha256sum <"$root/p21-window.bin") || return 1
  refused_hash=$(sha256sum <"$root/p21-refused.bin") || return 1
  picker_hash=$(sha256sum <"$root/p21-picker.bin") || return 1
  [[ "$expected" == *";picker_sha256=${picker_hash%% *};"* &&
     "$expected" == *";window_sha256=${window_hash%% *};"* &&
     "$expected" == *";refused_sha256=${refused_hash%% *};"* ]]
}

replay_imbuement_capture() {
  local log=$1 capture_dir=$2 replay_log=$3 status=$4
  local test=imbue::e2e_p21::e2e_p21_replays_imbuement_window_and_refusal
  local input_test=play::tests::feature_0068_imbue::scope_materials::p21_live_shrine_selection_replays_exact_query
  local started=$SECONDS
  if grep -q '^SEAM_EVIDENCE e2e_all scenario=P21\.client status=FAIL ' "$log"; then
    return 1
  fi
  if [[ "$status" == 0 ]] &&
    [[ $(grep -c '^SEAM_EVIDENCE e2e_all scenario=P21\.full status=PASS ' "$log") == 1 ]] &&
    p21_capture_matches "$log" "$capture_dir" &&
    E2E_ALL_CAPTURE_DIR="$capture_dir" cargo +1.100.0 test --locked -p oteryn-client-ui --lib "$test" -- --ignored --exact >"$replay_log" 2>&1 &&
    grep -Fqx "test $test ... ok" "$replay_log" &&
    grep -Eq '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$replay_log" &&
    E2E_ALL_CAPTURE_DIR="$capture_dir" cargo +1.100.0 test --locked -p oteryn-client --lib "$input_test" -- --ignored --exact >"$replay_log.input" 2>&1 &&
    grep -Fqx "test $input_test ... ok" "$replay_log.input" &&
    grep -Eq '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$replay_log.input" &&
    p21_capture_matches "$log" "$capture_dir"; then
    printf 'SEAM_EVIDENCE e2e_all scenario=P21.client status=PASS seconds=%s evidence=replay:p21\n' "$((SECONDS - started))" >>"$log"
    return 0
  fi
  printf 'SEAM_EVIDENCE e2e_all scenario=P21.client status=FAIL seconds=%s evidence=replay:p21 cause=replay-failed\n' "$((SECONDS - started))" >>"$log"
  return 1
}

if [[ ${1:-} == --summarize ]]; then
  [[ $# == 3 && -r "$2" && "$3" =~ ^[a-z0-9_]+$ ]] || blocked invalid_summary_arguments
  summarize "$2" "$3"
  exit $?
fi

(( $# > 0 )) || blocked missing_group
for group in "$@"; do
  [[ "$group" =~ ^[a-z0-9_]+$ ]] || blocked invalid_group
done

uid=$(id -u 2>/dev/null) && [[ "$uid" =~ ^[0-9]+$ ]] || blocked uid_unavailable
[[ "$uid" != 0 ]] || blocked running_as_root
[[ $(stat -c %u / 2>/dev/null) == 0 && $(stat -c %u /tmp 2>/dev/null) == 0 ]] \
  || blocked need_escalated_sandbox

export OTERYN_AUTO_START=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
# shellcheck source=/dev/null
source /workspace/oteryn-env/env.sh >/dev/null 2>&1 || blocked cloud_env_unavailable
export OTERYN_AUTO_START=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
unset RUNNER_TEMP
docker info >/dev/null 2>&1 || blocked docker_unavailable

script_dir=$(dirname -- "${BASH_SOURCE[0]}")
cd -- "$script_dir/../../.." 2>/dev/null || blocked checkout_unavailable
work_parent="$(select_work_parent "${TMPDIR:-}" /tmp)" || blocked work_dir_unavailable
work_dir=$(mktemp -d "$work_parent/node-boot-cloud.XXXXXX" 2>/dev/null) || blocked work_dir_unavailable
printf 'Node boot logs are in %s\n' "$work_dir" >&2

failed=0
index=0
for group in "$@"; do
  index=$((index + 1))
  log="$work_dir/$index-$group.log"
  started=$SECONDS
  status=0
  if selected_imbuement_replay "$group"; then
    capture_dir=$(mktemp -d "$work_dir/$index-capture.XXXXXX") || blocked work_dir_unavailable
    E2E_ALL_CAPTURE_DIR="$capture_dir" NODE_BOOT_UNPRIVILEGED=1 NODE_BOOT_E2E_ONLY="$group" \
      bash tools/qualification/node_boot/run.sh > "$log" 2>&1 || status=$?
    replay_imbuement_capture "$log" "$capture_dir" "$work_dir/$index-imbuement.log" "$status" || status=1
  else
    NODE_BOOT_UNPRIVILEGED=1 NODE_BOOT_E2E_ONLY="$group" \
      bash tools/qualification/node_boot/run.sh > "$log" 2>&1 || status=$?
  fi
  summarize "$log" "$group" "$((SECONDS - started))" "$status" || failed=1
  [[ "$status" == 0 ]] || failed=1
done
exit "$failed"
