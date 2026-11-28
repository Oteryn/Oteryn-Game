#!/usr/bin/env bash

# Stage the committed NPC project and prepare the node's serve arguments.
node_boot_stage_npc_data() {
  (
    umask 022
    python3 "$GAME_SOURCE/deploy/synology-game/stage_npc_data.py" \
      "$GAME_SOURCE/deploy/synology-game/npc-data.pin.json" "$GAME_SOURCE" "$WORK/npc-data" >&2
  )
  "${as_operator[@]}" mv -- "$WORK/npc-data" "$BASE/npc-data"
  NODE_NPC_ARGS=(--npc-data-project "$BASE/npc-data/content/world"
    --npc-data-sha256 "$(<"$BASE/npc-data/PROJECT_SHA256")")
}
