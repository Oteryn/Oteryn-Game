#!/usr/bin/env bash
# Print migration numbers (first four digits) that appear more than once on a ref,
# then migration names (the file name without its number) that appear more than once.
set -euo pipefail
ref="${1:-origin/main}"
files=$(git ls-tree --name-only "$ref" apps/game-server/migrations/ | xargs -r -n1 basename)
printf '%s\n' "$files" | cut -c1-4 | sort | uniq -d
printf '%s\n' "$files" | cut -c6- | sort | uniq -d | sed 's/^/name: /'
