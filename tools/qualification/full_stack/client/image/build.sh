#!/usr/bin/env bash
# build.sh <client binary> <image tag>: stages the client and its files, then builds the image.
# Build the binary on Debian bookworm or older, so that its glibc matches the image.
set -euo pipefail
client=$(realpath "$1")
tag=$2
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(git -C "$here" rev-parse --show-toplevel)
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT

mkdir "$stage/assets"
git -C "$root" archive HEAD content/assets/files imports/official/client-assets \
  content/world/placements content/cosmetics/outfits | tar -x -C "$stage/assets"
git -C "$root" archive HEAD:apps/client/installer ui-assets | tar -x -C "$stage"
cp "$here/../../requirements.txt" "$here/../browser_shim.py" "$here/client_check.py" "$stage/"
install -m 0755 "$client" "$stage/oteryn-client"
chmod 0755 "$stage/browser_shim.py" "$stage/client_check.py"
docker build --platform linux/amd64 \
  --label "org.opencontainers.image.revision=$(git -C "$root" rev-parse HEAD)" \
  -f "$here/Dockerfile" -t "$tag" "$stage"
