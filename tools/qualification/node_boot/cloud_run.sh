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
      $3 ~ /^scenario=([[:alnum:]_.-]+\.full|P08\.client)$/ && $4 ~ /^status=(PASS|FAIL)$/ {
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
      printf "%s|%s|%s\n", row, verdict, reason
    }' < "$log") || return 1

  grep -aE '^NODE_BOOT_PORTS ([A-Z_]+=[0-9]+ ?)+$' "$log" | sort -u || true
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
[[ $(stat -c %u / 2>/dev/null) == 0 ]] \
  || blocked need_escalated_sandbox

export OTERYN_AUTO_START=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
# shellcheck source=/dev/null
source /workspace/oteryn-env/env.sh >/dev/null 2>&1 || blocked cloud_env_unavailable
export OTERYN_AUTO_START=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
RUNNER_TEMP="$(select_work_parent /tmp /var/tmp /dev/shm "${RUNNER_TEMP:-}" /workspace)" \
  || blocked work_dir_unavailable
export RUNNER_TEMP
docker info >/dev/null 2>&1 || blocked docker_unavailable

script_dir=$(dirname -- "${BASH_SOURCE[0]}")
cd -- "$script_dir/../../.." 2>/dev/null || blocked checkout_unavailable
work_dir=$(mktemp -d "$RUNNER_TEMP/node-boot-cloud.XXXXXX" 2>/dev/null) || blocked work_dir_unavailable
printf 'Node boot logs are in %s\n' "$work_dir" >&2

child_pid=
interrupt_run() {
  trap '' INT TERM
  if [[ -n "$child_pid" ]]; then
    kill -TERM "$child_pid" 2>/dev/null || true
    wait "$child_pid" || true
  fi
  exit "$1"
}
trap 'interrupt_run 130' INT
trap 'interrupt_run 143' TERM

p08_selected() {
  [[ "$1" == rows ]] || return 1
  NODE_BOOT_E2E_ONLY=rows python3 - <<'PY_P08_BATCH'
import sys

sys.path.insert(0, "tools/qualification/node_boot")
from row_selection import selected_rows

rows = selected_rows()
if not rows:
    raise SystemExit(2)
raise SystemExit("P08.client" not in rows)
PY_P08_BATCH
}

p08_replay() {
  local capture_dir=$1 log=$2 replay_log=$3 marker session digest
  local test=weapon_proficiency::e2e_p08::e2e_p08_replays_catalogue_browse_select_and_stale_refusal
  marker=$(sed -nE 's/^SEAM_EVIDENCE e2e_capture scenario=P08\.client status=CAPTURED evidence=session=([0-9a-f-]{36});sha256=([0-9a-f]{64})$/\1 \2/p' "$log")
  [[ "$marker" =~ ^([0-9a-f-]{36})\ ([0-9a-f]{64})$ ]] || return 1
  session=${BASH_REMATCH[1]} digest=${BASH_REMATCH[2]}
  E2E_ALL_CAPTURE_DIR="$capture_dir" P08_CAPTURE_SESSION="$session" P08_CAPTURE_SHA256="$digest" \
    cargo +1.100.0 test --locked -p oteryn-client-ui --lib "$test" -- --ignored --exact > "$replay_log" 2>&1 \
    && [[ $(grep -Fxc "test $test ... ok" "$replay_log") == 1 ]] \
    && [[ $(grep -Ec '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$replay_log") == 1 ]]
}

# Use separate nodes so the full journey cannot supply the client's pre-state.
# The paired invocation is the qualification entry point for P08.full.
if [[ $# == 1 && "$1" == p08 ]]; then
  # Allocate both port sets together so the sibling stacks cannot request the same listeners.
  paired_ports=$(python3 - <<'PY_PORTS'
import socket

names = (
    "NODE_BOOT_PG_PORT", "NODE_BOOT_PLATFORM_PORT", "NODE_BOOT_GAME_PORT",
    "GAME_PLATFORM_PLATFORM_PG_PORT", "GAME_PLATFORM_HTTP_PORT",
    "GAME_PLATFORM_INTERNAL_PORT", "GAME_PLATFORM_ADMISSION_PORT",
    "GAME_PLATFORM_GATEWAY_PORT",
)
sockets = [socket.socket() for _ in range(2 * len(names))]
for listener in sockets:
    listener.bind(("127.0.0.1", 0))
for name, listener in zip(names * 2, sockets):
    print(f"{name}={listener.getsockname()[1]}")
PY_PORTS
  ) || blocked p08_port_allocation_failed
  mapfile -t paired_port_env <<< "$paired_ports"
  env "${paired_port_env[@]:0:8}" P08_PAIRED_FULL=1 OTERYN_E2E_ROW_BATCH=56:1 \
    bash "${BASH_SOURCE[0]}" rows > "$work_dir/p08-full.log" 2>&1 &
  full_pid=$!
  env "${paired_port_env[@]:8:8}" OTERYN_E2E_ROW_BATCH=163:1 \
    bash "${BASH_SOURCE[0]}" rows > "$work_dir/p08-client.log" 2>&1 &
  client_pid=$!
  trap 'kill -TERM "$full_pid" "$client_pid" 2>/dev/null; wait; exit 130' INT
  trap 'kill -TERM "$full_pid" "$client_pid" 2>/dev/null; wait; exit 143' TERM
  full_status=0 client_status=0
  wait "$full_pid" || full_status=$?
  wait "$client_pid" || client_status=$?

  full_log="$work_dir/p08-full.log"
  client_log="$work_dir/p08-client.log"
  if [[ "$client_status" != 0 ]] || [[ $(grep -c '^P08\.client|PASS|' "$client_log") != 1 ]]; then
    sed -e 's/^P08|PASS|.*/P08|FAIL|required_client_replay_failed/' -e 's/^P08|/P08.full|/' "$full_log"
    cat "$client_log"
    exit 1
  fi
  sed 's/^P08|/P08.full|/' "$full_log"
  cat "$client_log"
  [[ "$full_status" == 0 && $(grep -c '^P08|PASS|' "$full_log") == 1 ]]
  exit $?
fi

failed=0
index=0
for group in "$@"; do
  index=$((index + 1))
  log="$work_dir/$index-$group.log"
  started=$SECONDS
  status=0
  capture_dir=
  capture_env=()
  if p08_selected "$group"; then
    capture_dir=$(mktemp -d "$work_dir/p08-capture.XXXXXX") || blocked p08_capture_dir_unavailable
    capture_env=("E2E_ALL_CAPTURE_DIR=$capture_dir")
  elif [[ $? != 1 ]]; then
    blocked invalid_row_batch
  fi
  env "${capture_env[@]}" NODE_BOOT_UNPRIVILEGED=1 NODE_BOOT_E2E_ONLY="$group" \
    bash tools/qualification/node_boot/run.sh > "$log" 2>&1 &
  child_pid=$!
  wait "$child_pid" || status=$?
  child_pid=
  p08_replayed=0
  if [[ -n "$capture_dir" ]] || grep -aEq '^SEAM_EVIDENCE (e2e_all|e2e_capture) scenario=P08\.client ' "$log"; then
    if [[ -n "$capture_dir" && "$status" == 0 ]] && p08_replay "$capture_dir" "$log" "$work_dir/$index-p08-replay.log"; then
      p08_replayed=1
      line="SEAM_EVIDENCE e2e_all scenario=P08.client status=PASS evidence=live_capture_replayed capture=$capture_dir replay=$work_dir/$index-p08-replay.log"
    else
      line="SEAM_EVIDENCE e2e_all scenario=P08.client status=FAIL evidence=live_capture_or_replay_failed"
      status=1
    fi
    printf '%s\n' "$line" | tee -a "$log"
  fi
  if [[ "$p08_replayed" == 0 && "${P08_PAIRED_FULL:-}" != 1 ]] \
    && grep -aEq '^SEAM_EVIDENCE e2e_all scenario=P08\.full status=PASS([[:space:]]|$)' "$log"; then
    sed -i -E 's/^(SEAM_EVIDENCE e2e_all scenario=P08\.full) status=PASS.*/\1 status=FAIL evidence=required_client_replay_failed/' "$log"
    status=1
  fi
  summarize "$log" "$group" "$((SECONDS - started))" "$status" || failed=1
  [[ "$status" == 0 ]] || failed=1
done
exit "$failed"
