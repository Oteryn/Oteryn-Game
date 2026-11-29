#!/usr/bin/env bash
# Run W06 with the existing Echo rolls on a fresh, dedicated qualification stack.
set -euo pipefail
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$root"

export NODE_BOOT_WORLD=1 NODE_BOOT_SPELLS=0 NODE_BOOT_SKIP_BASIC=1
export NODE_BOOT_KEEP_STACK=0 NODE_BOOT_REUSE_STACK=0
export NODE_BOOT_E2E_ONLY=rows OTERYN_E2E_ROW_BATCH=295:1 NODE_BOOT_PROFILE=knight
export OTERYN_NODE_BOOT_REAL_CLOCK=0 OTERYN_QUALIFICATION_ECHO_PORTAL=1
# Give the W06 client an unambiguous directory for the dedicated node's log.
export OTERYN_W06_NODE_LOG_ROOT
OTERYN_W06_NODE_LOG_ROOT=$(mktemp -d "${RUNNER_TEMP:-/tmp}/w06-node-logs.XXXXXX")
trap 'rmdir -- "$OTERYN_W06_NODE_LOG_ROOT" 2>/dev/null || true' EXIT
RUNNER_TEMP="$OTERYN_W06_NODE_LOG_ROOT" bash tools/qualification/node_boot/run.sh
