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

failed=0
index=0
for group in "$@"; do
  index=$((index + 1))
  log="$work_dir/$index-$group.log"
  started=$SECONDS
  status=0
  capture_env=()
  c11_row=
  if [[ "$group" == rows ]]; then
    batch=${OTERYN_E2E_ROW_BATCH-0:15}
    if [[ "$batch" == all ]] || python3 - "$batch" <<'PY_C11_BATCH'
import re
import sys

match = re.fullmatch(r"\+?([0-9]+):\+?([0-9]+)", sys.argv[1])
if match is None:
    sys.exit(1)
start, length = map(int, match.groups())
sys.exit(0 if any(start <= row < start + length for row in (11, 96)) else 1)
PY_C11_BATCH
    then
      case "$batch" in
        11:1) c11_row=C11.full ;;
        96:1) c11_row=C11.client ;;
        *)
          printf '%s\n' 'CLOUD_RUN C11 status=FAIL evidence=requires-exact-selector-11:1-or-96:1'
          failed=1
          continue
          ;;
      esac
    fi
  fi
  if [[ -n "$c11_row" ]]; then
    capture_dir="$(mktemp -d "$work_dir/c11.XXXXXX")" || exit 1
    capture_run="${capture_dir##*/}"
    capture_env=("E2E_ALL_CAPTURE_DIR=$capture_dir" "C11_CAPTURE_RUN=$capture_run" CARGO_BUILD_JOBS=2)
  fi
  env "${capture_env[@]}" NODE_BOOT_UNPRIVILEGED=1 NODE_BOOT_E2E_ONLY="$group" \
    bash tools/qualification/node_boot/run.sh > "$log" 2>&1 &
  child_pid=$!
  wait "$child_pid" || status=$?
  child_pid=
  if (( ${#capture_env[@]} )); then
    mapfile -t captures < <(sed -n 's/^SEAM_EVIDENCE C11_CAPTURED //p' "$log")
    required_live_verdict=0
    if [[ "$c11_row" == C11.full ]]; then
      required_live_verdict=1
    fi
    mapfile -t c11_verdicts < <(grep -aE "^SEAM_EVIDENCE e2e_(all|capture) scenario=${c11_row/./[.]} status=" "$log")
    if [[ "$status" == 0 && ${#captures[@]} == 1 && "${captures[0]}" == "run=$capture_run "* ]] &&
        [[ ${#c11_verdicts[@]} == "$required_live_verdict" &&
           ( "$required_live_verdict" == 0 || "${c11_verdicts[0]}" == *" status=CAPTURED "* ) ]] &&
        env "${capture_env[@]}" "C11_CAPTURE_EVIDENCE=${captures[0]}" \
          cargo test --locked -p oteryn-client --features bevy-shell --lib \
          bevy_shell::game_ui::hud::status_icons::tests::c11_replay::c11_live_native_replay \
          -- --exact --ignored --nocapture > "$capture_dir/replay.log" 2>&1 &&
        grep -Eq '^test .*::c11_live_native_replay \.\.\. ok$' "$capture_dir/replay.log" &&
        grep -q '^test result: ok\. 1 passed; 0 failed;' "$capture_dir/replay.log"; then
      printf 'C11_REPLAY run=%s capture=%s log=%s status=PASS\n' \
        "$capture_run" "$capture_dir/c11-capture.json" "$capture_dir/replay.log" | tee -a "$log"
      printf 'SEAM_EVIDENCE e2e_all scenario=%s status=PASS evidence=wheel-relog-four-five-native-hud-live-replay\n' "$c11_row" >> "$log"
    else
      if ! grep -Fq "SEAM_EVIDENCE e2e_all scenario=$c11_row status=FAIL " "$log"; then
        printf 'SEAM_EVIDENCE e2e_all scenario=%s status=FAIL evidence=missing-live-capture-or-native-replay-failed\n' "$c11_row" >> "$log"
      fi
      printf '%s\n' 'NODE_BOOT_RESULT=NODE_BOOT_FAIL mode=unprivileged' >> "$log"
      status=1
    fi
    grep -aF "SEAM_EVIDENCE e2e_all scenario=$c11_row status=" "$log"
    grep -a '^NODE_BOOT_RESULT=' "$log" | tail -1
  fi
  summarize "$log" "$group" "$((SECONDS - started))" "$status" || failed=1
  [[ "$status" == 0 ]] || failed=1
done
exit "$failed"
