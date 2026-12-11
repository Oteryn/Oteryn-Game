#!/usr/bin/env bash
set +x
set -euo pipefail
[[ "${1:-}" == portal && $# == 1 ]] || { echo 'Usage: run.sh portal' >&2; exit 2; }
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec bash "$here/docker.sh" test
