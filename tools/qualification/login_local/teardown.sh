#!/usr/bin/env bash
set -euo pipefail
set +x
work=$1 base=$2 game_db=$3 portal_db=$4 rust_container=$5 portal_pid=$6 node_pid=$7
# Match a retained process against this run before signaling its PID.
if [[ -n "$node_pid" && -r "/proc/$node_pid/cmdline" ]] &&
   grep -aFq -- "$base/node/node.toml" "/proc/$node_pid/cmdline"; then
  sudo kill -TERM "$node_pid" 2>/dev/null || true
fi
if [[ -n "$portal_pid" && -r "/proc/$portal_pid/cmdline" ]] &&
   grep -aFq -- "$work/seed-plan.json" "/proc/$portal_pid/cmdline"; then
  kill -TERM "$portal_pid" 2>/dev/null || true
  # The harness terminates its children and drops its fresh database.
  for _ in $(seq 1 25); do
    kill -0 "$portal_pid" 2>/dev/null || break
    sleep 1
  done
  if kill -0 "$portal_pid" 2>/dev/null; then
    echo 'login-local portal teardown timed out' >&2
    exit 1
  fi
fi
docker info >/dev/null 2>&1
for container in "$game_db" "$portal_db" "$rust_container"; do
  if docker container inspect "$container" >/dev/null 2>&1; then
    docker rm --force --volumes "$container" >/dev/null
  fi
done
if [[ -d "$base" ]]; then sudo rm -rf -- "$base"; fi
rm -rf -- "$work"
