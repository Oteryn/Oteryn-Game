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

w15a_selected() {
  local batch=$1 start count
  [[ "$batch" == all ]] && return 0
  [[ "$batch" =~ ^[+]?[0-9]+:[+]?[0-9]+$ ]] || return 1
  start=${batch%:*}
  count=${batch#*:}
  awk -v start="$start" -v count="$count" \
    'BEGIN { exit !(start + 0 <= 211 && count + 0 > 211 - start) }'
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
  capture_env=()
  if [[ "$group" == rows && "${NODE_BOOT_WORLD:-1}" == 1 && "${NODE_BOOT_SPELLS:-0}" == 0 ]] \
    && w15a_selected "${OTERYN_E2E_ROW_BATCH:-}"; then
    captures=$(mktemp -d "$work_dir/w15a.XXXXXX") || blocked capture_dir_unavailable
    capture_env+=("E2E_ALL_CAPTURE_DIR=$captures")
  fi
  NODE_BOOT_UNPRIVILEGED=1 NODE_BOOT_E2E_ONLY="$group" \
    env "${capture_env[@]}" bash tools/qualification/node_boot/run.sh > "$log" 2>&1 || status=$?
  if (( ${#capture_env[@]} )); then
    if ! grep -q '^SEAM_EVIDENCE e2e_all scenario=W15a.client status=FAIL ' "$log"; then
      mapfile -t sessions < <(sed -nE 's/^SEAM_EVIDENCE e2e_capture scenario=W15a\.client status=CAPTURED evidence=session=([0-9a-f-]{36}) .*/\1/p' "$log")
      if [[ "$status" == 0 && ${#sessions[@]} == 1 ]] &&
        env "${capture_env[@]}" W15A_REPLAY_SESSION="${sessions[0]}" cargo test --locked -p oteryn-client-runtime --lib e2e_w15a_quest_journal_payloads_replay_into_the_quest_reducer -- --ignored > "$work_dir/$index-replay.log" 2>&1 &&
        grep -q '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$work_dir/$index-replay.log"; then
        printf 'SEAM_EVIDENCE e2e_all scenario=W15a.client status=PASS seconds=%s evidence=verified_capture session=%s\n' "$((SECONDS - started))" "${sessions[0]}" >> "$log"
      else
        printf 'SEAM_EVIDENCE e2e_all scenario=W15a.client status=FAIL seconds=0 evidence=capture_or_replay_failed\n' >> "$log"
        status=1
      fi
    fi
    grep '^SEAM_EVIDENCE e2e_all scenario=W15a.client status=' "$log"
    if grep -q '^SEAM_EVIDENCE e2e_all scenario=W15a.client status=FAIL ' "$log"; then status=1; fi
  fi
  summarize "$log" "$group" "$((SECONDS - started))" "$status" || failed=1
  [[ "$status" == 0 ]] || failed=1
done
exit "$failed"
