#!/usr/bin/env bash
# Print migration numbers (first four digits) that appear more than once on a ref,
# then migration names (the file name without its number) that appear more than once.
set -euo pipefail
ref="${1:-origin/main}"
files=$(git ls-tree --name-only "$ref" apps/game-server/migrations/ | xargs -r -n1 basename)
printf '%s\n' "$files" | cut -c1-4 | sort | uniq -d
# Both historical deletion migrations are in deployed ledgers. Only this exact
# pair is allowed; a third file with the same name still reports a duplicate.
printf '%s\n' "$files" | awk '
{
    name = substr($0, 6)
    counts[name]++
    present[$0] = 1
}
END {
    for (name in counts) {
        if (counts[name] < 2) continue
        if (counts[name] == 2 && name == "character_deletion_before_progression.sql" &&
            present["4224_" name] && present["4249_" name]) continue
        print "name: " name
    }
}' | sort
