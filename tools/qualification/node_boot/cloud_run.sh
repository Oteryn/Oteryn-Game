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

g24_selected() {
  [[ "$1" == rows ]] || return 1
  python3 - "${OTERYN_E2E_ROW_BATCH-0:15}" <<'PYTHON'
import re
import sys

selector = sys.argv[1]
if selector == "all":
    sys.exit(0)
if not re.fullmatch(r"[0-9]+:[0-9]+", selector):
    sys.exit(1)
start, count = map(int, selector.split(":"))
sys.exit(not (start <= 256 < start + count))
PYTHON
}

g24_replay() {
  local capture_dir=$1 node_log=$2 replay_log=$3 buyer seller
  buyer=$(awk '$1 == "SEAM_EVIDENCE" && $2 == "G24_CAPTURE" && $3 == "role=buyer" {
    sub(/^sha256=/, "", $4); print $4
  }' "$node_log")
  seller=$(awk '$1 == "SEAM_EVIDENCE" && $2 == "G24_CAPTURE" && $3 == "role=seller" {
    sub(/^sha256=/, "", $4); print $4
  }' "$node_log")
  [[ "$buyer" =~ ^[a-f0-9]{64}$ && "$seller" =~ ^[a-f0-9]{64}$ ]] || return 1
  [[ -s "$capture_dir/buyer.json" && -s "$capture_dir/seller.json" ]] || return 1
  local test_name=play::tests::feature_0063_market::g24_replays_live_buyer_and_seller_history
  G24_CAPTURE_DIR="$capture_dir" G24_BUYER_SHA256="$buyer" G24_SELLER_SHA256="$seller" \
    cargo test --locked -p oteryn-client --lib "$test_name" \
      -- --exact --ignored --nocapture > "$replay_log" 2>&1 || return 1
  [[ $(grep -c '^running 1 test$' "$replay_log") == 1 ]] &&
    [[ $(grep -Fxc "test $test_name ... ok" "$replay_log") == 1 ]] &&
    [[ $(grep -c '^test result: ok\. 1 passed; 0 failed; 0 ignored;' "$replay_log") == 1 ]]
}

failed=0
index=0
for group in "$@"; do
  index=$((index + 1))
  log="$work_dir/$index-$group.log"
  started=$SECONDS
  status=0
  capture_dir=
  if g24_selected "$group"; then
    capture_dir=$(mktemp -d "$work_dir/g24-capture.XXXXXX") || blocked work_dir_unavailable
  fi
  G24_CAPTURE_DIR="$capture_dir" NODE_BOOT_UNPRIVILEGED=1 NODE_BOOT_E2E_ONLY="$group" \
    bash tools/qualification/node_boot/run.sh > "$log" 2>&1 &
  child_pid=$!
  wait "$child_pid" || status=$?
  child_pid=
  summarize "$log" "$group" "$((SECONDS - started))" "$status" || failed=1
  [[ "$status" == 0 ]] || failed=1
  if [[ -n "$capture_dir" ]]; then
    replay_log="$work_dir/$index-g24-replay.log"
    if [[ "$status" == 0 ]] && g24_replay "$capture_dir" "$log" "$replay_log"; then
      printf 'G24.client|PASS|capture=%s replay=%s\n' "$capture_dir" "$replay_log"
    else
      printf 'G24.client|FAIL|capture=%s replay=%s\n' "$capture_dir" "$replay_log"
      failed=1
    fi
  fi
done
exit "$failed"
