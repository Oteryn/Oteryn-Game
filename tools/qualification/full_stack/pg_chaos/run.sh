#!/usr/bin/env bash
set +x
set -euo pipefail
umask 077

[[ $# == 8 && "${FULL_STACK_E2E:-}" == 1 && "${FULL_STACK_STORE:-}" == 0 ]] || exit 2
case "$1" in
    S1) limit=165s ;;
    S2) limit=150s ;;
    S3) limit=215s ;;
    *) exit 2 ;;
esac
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# Leave time for Python's signal handler to remove the DROP rule and collect evidence.
if timeout --kill-after=15s "$limit" python3 "$here/scenarios.py" "$@"; then
  printf 'PG_CHAOS %s PASS\n' "$1"
else
  status=$?
  printf 'PG_CHAOS %s FAIL exit=%s\n' "$1" "$status"
  exit "$status"
fi
