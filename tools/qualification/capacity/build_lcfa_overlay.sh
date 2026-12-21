#!/usr/bin/env bash
# Hosted CI only; prepared private archive, no publishing or retagging.
# Usage: build-archived-game-overlay.sh ARCHIVE CANDIDATE_SHA APPROVED_CHANGED_PATH...
set -euo pipefail

baseline=ca4a171c35e4e3715a3048a95e7ea4a5ac605b92
platform=615f3adaf8009f19eef4594fc3cf46f6cb91aca2
archive_sha=c077e9b3acca2d3ed4e368d6c818fd5fc7d87ec7ac37ce0452015e09e351e447
[[ $# -ge 3 ]] || { echo 'Required: verified artifact archive, candidate and exact reviewed diff paths' >&2; exit 2; }
archive=$1
candidate=$2
shift 2
[[ "${GITHUB_ACTIONS:-}" == true && "${CI:-}" == true ]]
[[ "$candidate" =~ ^[0-9a-f]{40}$ && "$candidate" == "${GAME_FIX_SHA:-}" && "$candidate" != "$baseline" ]]
expected_parent="${GAME_FIX_PARENT:-$baseline}"
[[ "$expected_parent" =~ ^[0-9a-f]{40}$ ]]
[[ "$(git rev-parse HEAD)" == "$candidate" && "$(git show -s --format=%P HEAD)" == "$expected_parent" ]]
git merge-base --is-ancestor "$baseline" "$candidate"
[[ "$(sha256sum < "$archive" | cut -d' ' -f1)" == "$archive_sha" ]]

tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
git diff --name-only --no-renames -z "$baseline" "$candidate" > "$tmp/changed"
python3 - "$tmp/changed" "$@" <<'PY'
import os, sys
from pathlib import Path
changed = set(Path(sys.argv[1]).read_bytes().split(b"\0")) - {b""}
approved = {os.fsencode(p) for p in sys.argv[2:]}
# Never permit changes to content, pins, toolchain, world compiler, or bake scripts.
# Exact approved files come from the trusted branch-only workflow, not a PR input.
blocked_dirs = (
    b"content/", b"tools/world-bundle-compiler/", b"crates/world-bundle/",
    b"deploy/oracle/", b"deploy/synology-game/", b".cargo/",
)
blocked_files = {
    b"Cargo.lock", b"Cargo.toml", b"rust-toolchain.toml", b".dockerignore",
}
if not changed or changed != approved or any(
    p in blocked_files or p.startswith(blocked_dirs) for p in changed
):
    raise SystemExit("candidate diff differs from exact reviewed binary-only change set")
PY

old="oteryn-full-stack-game:$baseline"
portal="oteryn-full-stack-portal:$platform"
output="oteryn-full-stack-game:$candidate"
revision() { docker image inspect -f '{{index .Config.Labels "org.opencontainers.image.revision"}}' "$1"; }
[[ "$(docker info -f '{{.OSType}}/{{.Architecture}}')" == linux/x86_64 ]]
export BUILDX_BUILDER=default
[[ "$(docker buildx inspect default | awk '$1 == "Driver:" { print $2 }')" == docker ]]
# Only the disposable hosted daemon is selected above. Refuse existing mismatched tags.
if docker image inspect "$old" >/dev/null 2>&1 || docker image inspect "$portal" >/dev/null 2>&1 ||
   docker image inspect "$output" >/dev/null 2>&1; then
  echo 'Refusing to overwrite an existing image; start a fresh disposable CI runner' >&2
  exit 3
fi
zstd -dc -- "$archive" | docker load
[[ "$(revision "$old")" == "$baseline" && "$(revision "$portal")" == "$platform" ]]
[[ "$(docker image inspect -f '{{.Os}}/{{.Architecture}}' "$old")" == linux/amd64 ]]
[[ "$(docker image inspect -f '{{.Os}}/{{.Architecture}}' "$portal")" == linux/amd64 ]]
verify_inputs() {
  docker run --rm --network none --entrypoint /bin/sh "$1" -ec '
    cd /opt/oteryn-game
    test -f INPUTS.sha256
    test -z "$(find . ! -type d ! -type f -print -quit)"
    find . -type f ! -path ./INPUTS.sha256 -print0 |
      LC_ALL=C sort -z | xargs -0 sha256sum | cmp - INPUTS.sha256
    sha256sum INPUTS.sha256
  '
}
before=$(verify_inputs "$old")
old_id=$(docker image inspect -f '{{.Id}}' "$old")
portal_id=$(docker image inspect -f '{{.Id}}' "$portal")

mkdir "$tmp/src"
git archive "$candidate" | (umask 022; tar -x -C "$tmp/src")
python3 - "$tmp/src/deploy/oracle/game.Dockerfile" "$tmp/Overlay.Dockerfile" <<'PYDOCKER'
import sys
from pathlib import Path
src, dst = map(Path, sys.argv[1:])
raw = src.read_bytes()
needle = b"\nRUN cargo build --locked --release --jobs 2 -p oteryn-game-server --bins\n"
if raw.count(needle) != 1:
    raise SystemExit("unexpected pinned server build command")
dst.write_bytes(raw.replace(needle, needle.replace(b"--jobs 2", b"--jobs 1")))
PYDOCKER
cat >> "$tmp/Overlay.Dockerfile" <<'DOCKERFILE'

# Reuse only the verified baseline runtime filesystem, not the server executables.
# Docker's final target depends on build but not world-bundle-build/node-inputs.
FROM oteryn-full-stack-game:ca4a171c35e4e3715a3048a95e7ea4a5ac605b92 AS archived-assets-overlay
ARG GAME_SOURCE_SHA
LABEL org.opencontainers.image.revision="$GAME_SOURCE_SHA" \
      com.oteryn.diagnostic.assets-revision="ca4a171c35e4e3715a3048a95e7ea4a5ac605b92"
COPY --from=build /src/target/release/oteryn-game-server /usr/local/bin/oteryn-game-server
COPY --from=build /src/target/release/oteryn-game-ops /usr/local/bin/oteryn-game-ops
COPY --from=build /src/target/release/oteryn-game-migrate /usr/local/bin/oteryn-game-migrate
DOCKERFILE
docker build --pull=false --platform linux/amd64 --target archived-assets-overlay \
  --build-arg "GAME_SOURCE_SHA=$candidate" -f "$tmp/Overlay.Dockerfile" -t "$output" "$tmp/src"
[[ "$(revision "$output")" == "$candidate" && "$(verify_inputs "$output")" == "$before" ]]
[[ "$(docker image inspect -f '{{.Id}}' "$old")" == "$old_id" ]]
[[ "$(docker image inspect -f '{{.Id}}' "$portal")" == "$portal_id" ]]
for field in .Config.User .Config.Entrypoint .Config.Cmd .Config.Env; do
  [[ "$(docker image inspect -f "{{json $field}}" "$old")" == \
     "$(docker image inspect -f "{{json $field}}" "$output")" ]]
done
docker run --rm --network none --entrypoint /usr/bin/sha256sum "$output" \
  /usr/local/bin/oteryn-game-server /usr/local/bin/oteryn-game-ops /usr/local/bin/oteryn-game-migrate
printf 'Verified Game binary revision=%s, assets revision=%s, unchanged Platform=%s\n' \
  "$candidate" "$baseline" "$platform"
