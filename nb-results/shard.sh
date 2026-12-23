#!/usr/bin/env bash
# usage: shard.sh START:END   (run from a checkout of 48d60a146a)
set -uo pipefail
ROWS=$1; RUN=51324469013; W=/srv/oteryn-shard; T=$W/tmp; export RUNNER_TEMP=$T
R=repos/oteryn/oteryn-game/actions
SRC=$(git rev-parse --show-toplevel); H=48d60a146a405de22bb5324ab835cb04cc4bd5c8
B=/home/runner/work/Oteryn-Game/Oteryn-Game # the build embeds this checkout path; prebuilt.py checks it
rm -rf "$B"; mkdir -p "$(dirname "$B")"
git -C "$SRC" cat-file -e "$H^{commit}" 2>/dev/null || git -C "$SRC" fetch -q origin claude/happy-davinci-ijz3wy-e2etrain || exit 8
git clone -q --shared --no-checkout "$SRC" "$B" && cd "$B" && git checkout -q --detach "$H" || exit 9
rm -rf "$W"; mkdir -p "$T/dl" "$T/out" "$T/logs"
docker info >/dev/null 2>&1 || { (dockerd >"$T/dockerd.log" 2>&1 &); for _ in $(seq 40); do docker info >/dev/null 2>&1 && break; sleep 1; done; }
python3 tools/qualification/node_boot/matrix.py plan --set custom --groups "" --rows "$ROWS" --batch 10 > "$T/shards.json" || exit 10
python3 -c "import json;s=json.load(open('$T/shards.json'));assert len(s)==1;json.dump(s[0],open('$T/shard.json','w'))" || exit 11
S=$(cat "$T/shard.json"); PREF=$(python3 -c "import json;print(json.load(open('$T/shard.json'))['platform_ref'])")
git init -q "$B/_platform" && git -C "$B/_platform" fetch -q --depth 1 https://github.com/Oteryn/Oteryn-Platform "$PREF" && git -C "$B/_platform" checkout -q FETCH_HEAD || exit 12
python3 tools/qualification/node_boot/prebuilt.py select "$S" | tee "$T/select.txt"
for v in $(sed -n 's/^main_variant=//p' "$T/select.txt") platform world-compiler; do
  id=""
  for _ in $(seq 80); do # the shared GitHub build may still be compiling
    id=$(gh api "$R/runs/$RUN/artifacts?per_page=100" --jq ".artifacts[]|select(.name==\"node-boot-build-$v\")|.id" | head -1)
    [ -n "$id" ] && break; sleep 30
  done
  [ -n "$id" ] || { echo "no artifact $v"; exit 13; }
  mkdir -p "$T/dl/$v"; gh api "$R/artifacts/$id/zip" > "$T/dl/$v/a.zip" && (cd "$T/dl/$v" && unzip -qo a.zip && rm a.zip) || exit 14
  python3 tools/qualification/node_boot/prebuilt.py unpack "$v" "$T/dl/$v/bundle.tar.gz" "$T/prebuilt" || exit 15
  rm -rf "$T/dl/$v"
done
python3 tools/qualification/node_boot/matrix.py export-env "$S" > "$T/shard.env" || exit 16
set -a; . "$T/shard.env"; set +a
export PLATFORM_SOURCE="$B/_platform" NODE_BOOT_PREBUILT_DIR="$T/prebuilt" GAME_PLATFORM_PREBUILT_DIR="$T/prebuilt" NODE_BOOT_FAILURE_LOG_DIR="$T/logs"
b=$SECONDS; bash tools/qualification/node_boot/run.sh > "$T/logs/qualification-client.log" 2>&1; code=$?
python3 tools/qualification/node_boot/matrix.py extract "$T/logs/qualification-client.log" "$T/out/result.json" --shard "$SHARD_NAME" --entry "$SHARD_ENTRY" --exit-code "$code" --seconds "$((SECONDS-b))"
for l in node.log qualification-client.log; do [ -f "$T/logs/$l" ] && python3 tools/qualification/node_boot/matrix.py redact "$T/logs/$l" "$T/out/$l"; done
{ echo "exit=$code seconds=$((SECONDS-b)) cpus=$(nproc)"; grep -E 'e2e_all scenario=|NODE_BOOT_RESULT=|reason=missing|BLOCKED reason' "$T/out/qualification-client.log" | cut -c1-400; } > "$T/out/summary.txt"
chmod -R a+rX "$T/out"; echo "FINISHED exit=$code"
