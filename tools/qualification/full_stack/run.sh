#!/usr/bin/env bash
set +x
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [[ $# == 1 && "$1" == portal ]]; then
  exec bash "$here/docker.sh" test
elif [[ $# == 2 && "$1" == pg_chaos && "$2" =~ ^S[123]$ ]]; then
  exec bash "$here/docker.sh" "$@"
fi
echo 'Usage: run.sh portal | run.sh pg_chaos S1|S2|S3' >&2
exit 2
