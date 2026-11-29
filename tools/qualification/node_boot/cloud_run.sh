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
      ($3 ~ /^scenario=[[:alnum:]_.-]+\.full$/ || $3 == "scenario=P09.client") && $4 ~ /^status=(PASS|FAIL)$/ {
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
  p09_required=()
  if [[ "$group" == rows ]]; then
    batch=${OTERYN_E2E_ROW_BATCH:-0:15}
    if [[ "$batch" == all ]]; then
      p09_required=(P09.client P09.full)
    elif [[ "$batch" =~ ^([0-9]{1,6}):([0-9]{1,6})$ ]]; then
      start=$((10#${BASH_REMATCH[1]}))
      length=$((10#${BASH_REMATCH[2]}))
      if (( start <= 55 && 55 - start < length )); then
        p09_required=(P09.client P09.full)
      elif (( start <= 164 && 164 - start < length )); then
        p09_required=(P09.client)
      fi
    fi
  fi
  if (( ${#p09_required[@]} )); then
    export E2E_ALL_CAPTURE_DIR="$work_dir/$index-captures"
    mkdir "$E2E_ALL_CAPTURE_DIR" || blocked p09_capture_directory
    # Build outside the live row deadline, including on a cold Cargo target.
    artifacts="$work_dir/$index-p09-build.json"
    CARGO_BUILD_JOBS=2 cargo +1.100.0 test --locked -p oteryn-client --features bevy-shell --lib \
      --no-run --message-format=json > "$artifacts" || blocked p09_client_build_failed
    P09_REPLAY_BINARY=$(python3 - "$artifacts" <<'PYTHON'
import json
import sys

with open(sys.argv[1]) as stream:
    artifacts = [json.loads(line) for line in stream]
executables = [
    artifact["executable"]
    for artifact in artifacts
    if artifact.get("reason") == "compiler-artifact"
    and artifact.get("target", {}).get("name") == "oteryn_client"
    and artifact.get("profile", {}).get("test")
    and artifact.get("executable")
]
if len(executables) != 1:
    sys.exit("expected exactly one P09 client test executable")
print(executables[0])
PYTHON
    ) || blocked p09_client_binary_missing
    [[ -x "$P09_REPLAY_BINARY" ]] || blocked p09_client_binary_missing
    export P09_REPLAY_BINARY
  fi
  status=0
  NODE_BOOT_UNPRIVILEGED=1 NODE_BOOT_E2E_ONLY="$group" \
    bash tools/qualification/node_boot/run.sh > "$log" 2>&1 &
  child_pid=$!
  wait "$child_pid" || status=$?
  child_pid=
  for row in "${p09_required[@]}"; do
    if [[ $(grep -aF "SEAM_EVIDENCE e2e_all scenario=$row status=PASS " "$log" | wc -l) != 1 ]]; then
      status=1
    fi
  done
  if (( ${#p09_required[@]} )) &&
    [[ $(grep -aEc '^SEAM_EVIDENCE P09_CAPTURE ' "$log") != 1 ||
       $(grep -aEc '^SEAM_EVIDENCE P09_REPLAY .*status=PASS .*p09_live_reward_wall_replay \.\.\. ok .*test result: ok\. 1 passed; 0 failed;' "$log") != 1 ]]; then
    status=1
  fi
  summarize "$log" "$group" "$((SECONDS - started))" "$status" || failed=1
  [[ "$status" == 0 ]] || failed=1
done
exit "$failed"
