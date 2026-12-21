#!/usr/bin/env bash
# OPS-NODE-BOOT-01 §4: physical qualification with the shipped binaries.
#
# The real Platform producer (S3-A/S3-B topology, one client identity for
# evidence and intents), a TLS-verified PostgreSQL 18.6, a system service
# user running `oteryn-game-server serve`, and root running
# `oteryn-game-ops` on a separate control-plane login. The node boots,
# waits for the operator's assignment, bootstraps Characters from real
# Platform intents through its control socket, and reproduces every #823
# SEAM stage against its own bound port.
set -Eeuo pipefail
umask 077

readonly PLATFORM_SHA=6b122337fbf36339d9cb845c70d049a50b357ca9
readonly TOPOLOGY_REVISION=wp5-node-boot-v1
readonly ACCOUNT_ID=01934f10-7c00-7000-8000-000000000001
readonly SECOND_ACCOUNT_ID=01934f10-7c00-7000-8000-000000000002
readonly PACKET_ACCOUNT_ID=01934f10-7c00-7000-8000-000000000003
readonly P04_ACCOUNT_ID=01934f10-7c00-7000-8000-000000000025
readonly P04_399_ACCOUNT_ID=01934f10-7c00-7000-8000-000000000026
readonly P04_400_ACCOUNT_ID=01934f10-7c00-7000-8000-000000000027
readonly SECOND_PACKET_ACCOUNT_ID=01934f10-7c00-7000-8000-000000000004
readonly C16C_ACCOUNT_ID=01934f10-7c00-7000-8000-00000000000f
readonly W10_ACCOUNT_ID=01934f10-7c00-7000-8000-00000000000e
readonly G01_ACCOUNT=01934f10-7c00-7000-8000-000000000021
readonly G17_ACCOUNT=01934f10-7c00-7000-8000-000000000020
readonly G23_ACCOUNT=01934f10-7c00-7000-8000-000000000023
readonly C11_ACCOUNT_ID=01934f10-7c00-7000-8000-000000000024
readonly W11_ACCOUNT_ID=01934f10-7c00-7000-8000-000000000022
readonly LIGHT_ACCOUNT_ID=01934f10-7c00-7000-8000-00000000000d
readonly EXTRA_WORLD_ACCOUNTS=(01934f10-7c00-7000-8000-000000000007 01934f10-7c00-7000-8000-000000000008 01934f10-7c00-7000-8000-000000000009 01934f10-7c00-7000-8000-00000000000a 01934f10-7c00-7000-8000-00000000000b 01934f10-7c00-7000-8000-00000000000c)
readonly C05_EXIVA_ACCOUNT=01934f10-7c00-7000-8000-00000000002b
readonly C05_TARGET_ACCOUNT=01934f10-7c00-7000-8000-00000000002c
readonly C06_CASTER_ACCOUNT=01934f10-7c00-7000-8000-000000000028
readonly C06_PEER_ACCOUNT=01934f10-7c00-7000-8000-000000000029
readonly C12_MONK_ACCOUNT=01934f10-7c00-7000-8000-00000000002a
readonly C20D_ACCOUNT=01934f10-7c00-7000-8000-00000000002e
readonly E03_CLIENT_ACCOUNT=01934f10-7c00-7000-8000-00000000002f
readonly C20B_ACCOUNT=01934f10-7c00-7000-8000-000000000030
readonly I08_ACCOUNT=01934f10-7c00-7000-8000-00000000002d
readonly FRESH_KEY_ID=node-boot-fresh-key-1
readonly RECOVERY_KEY_ID=node-boot-recovery-key-1
readonly WORLD_ID=01934f10-7c02-7001-805b-3b1122334401
readonly CHANNEL_ID=01934f10-7c03-7001-805b-3b1122334401
readonly INTENT_OPERATIONS=(01934f10-7c04-7001-805b-3b1122334401 01934f10-7c04-7002-805b-3b1122334402 01934f10-7c04-7003-805b-3b1122334403 01934f10-7c04-7004-805b-3b1122334404 01934f10-7c04-7007-805b-3b1122334407 01934f10-7c04-7008-805b-3b1122334408 01934f10-7c04-7009-805b-3b1122334409 01934f10-7c04-700a-805b-3b112233440a 01934f10-7c04-700b-805b-3b112233440b 01934f10-7c04-700c-805b-3b112233440c 01934f10-7c04-700d-805b-3b112233440d 01934f10-7c04-700e-805b-3b112233440e 01934f10-7c04-700f-805b-3b112233440f 01934f10-7c04-7020-805b-3b1122334420 01934f10-7c04-7021-805b-3b1122334421 01934f10-7c04-7023-805b-3b1122334423 01934f10-7c04-7024-805b-3b1122334424 01934f10-7c04-7025-805b-3b1122334425 01934f10-7c04-7026-805b-3b1122334426 01934f10-7c04-7027-805b-3b1122334427 01934f10-7c04-7028-805b-3b1122334428 01934f10-7c04-7029-805b-3b1122334429 01934f10-7c04-702a-805b-3b112233442a 01934f10-7c04-702b-805b-3b112233442b 01934f10-7c04-702c-805b-3b112233442c 01934f10-7c04-702e-805b-3b112233442e 01934f10-7c04-702f-805b-3b112233442f 01934f10-7c04-702d-805b-3b112233442d 01934f10-7c04-7030-805b-3b1122334430 01934f10-7c04-7022-805b-3b1122334422)
readonly SOULPIT_INSTANCE_ID=01934f10-7c05-7001-805b-3b1122334401
readonly SOULPIT_REPLACEMENT_INSTANCE_ID=01934f10-7c05-7002-805b-3b1122334401
# The v4 bootstrap intent explicitly binds name, sex and vocation.
readonly INTENT_NAMES=("Qualification One" "Qualification Two" "Packet One" "Packet Two" "Party One" "Party Two" "Party Three" "Party Four" "Sweep One" "Sweep Two" "Light Caster" "Primal Knight" "Rat Caster" "Returner Reward Player" "House Control Player" "Catalogue Player" "Monk Qualification Player" "Master Task Player" "Task Threshold Player" "Task Board Player" "Rune Caster" "Rune Target" "Augment Monk" "Locate Caster" "Locate Target" "Temple Respawn Player" "Coin Conversion Player" "Primal Bag Player" "Item Loss Player" "Boss Chain Knight")
# Runtime build writers bind to the shipped training formula's content revision,
# just as the S3-B seam does; progression is initialized from this interpretation.
# The served readiness.content_revision is this same revision: the quest and Task Board
# owners refuse a Character whose stored progression content differs from the served one.
readonly INTERPRETATION=(nb-profile-1 nb-ruleset-1 s3b-content-1 newhaven-starter-r1)
# The second, Open PvP (world_type=2) World of the World pass: its own Accounts, intents and node.
readonly PVP_WORLD_ID=01934f10-7c02-7002-805b-3b1122334402
readonly PVP_CHANNEL_ID=01934f10-7c03-7002-805b-3b1122334402
readonly PVP_ACCOUNT_IDS=(01934f10-7c00-7000-8000-000000000005 01934f10-7c00-7000-8000-000000000006)
readonly PVP_INTENT_OPERATIONS=(01934f10-7c04-7005-805b-3b1122334405 01934f10-7c04-7006-805b-3b1122334406)
readonly PVP_INTENT_NAMES=("Arena One" "Arena Two")
readonly PVP_DATABASE=oteryn_node_boot_pvp
readonly COMPOSE_FILE=tools/qualification/wp5_s3a/compose.yml
readonly COMPOSE_S3B=tools/qualification/wp5_s3b/compose.override.yml
readonly COMPOSE_OVERLAY=tools/qualification/node_boot/compose.override.yml
readonly PG_IMAGE=postgres:18.6-bookworm@sha256:bbf83594798e144bff365a9c191c5d779f181fb3135902064ab8ff11918020fc
# Local parallel stacks override the service user, base directory, Compose project and
# ports; CI keeps the defaults. Everything is checked before any sudo or Docker use:
# cleanup kills the service user's processes and removes BASE as root.
readonly NODE_BOOT_UNPRIVILEGED="${NODE_BOOT_UNPRIVILEGED:-0}"
result_mode=""
as_operator=(sudo)
as_service=()
if [[ "$NODE_BOOT_UNPRIVILEGED" == 1 ]]; then
  result_mode=" mode=unprivileged"
  as_operator=()
fi
blocked() { printf 'NODE_BOOT_RESULT=BLOCKED reason=%s%s\n' "$1" "$result_mode"; exit 2; }
if [[ "$NODE_BOOT_UNPRIVILEGED" == 1 && ( "${CI:-}" == true || -n "${GITHUB_ACTIONS:-}" ) ]]; then
  blocked unprivileged_mode_is_cloud_only
fi
if [[ "$NODE_BOOT_UNPRIVILEGED" != 1 ]]; then
  SERVICE_USER="${NODE_BOOT_SERVICE_USER:-oteryn-node-boot}"
  BASE="${NODE_BOOT_BASE:-/srv/oteryn-node-boot}"
  [[ "$SERVICE_USER" =~ ^oteryn-node-boot(-[a-z0-9]{1,16})?$ ]] || blocked invalid_service_user
  node_boot_tmp="$(realpath -m -- "${TMPDIR:-/tmp}")"
  if [[ "$BASE" != "$(realpath -m -- "$BASE")" ]] \
    || ! [[ "$BASE" == /srv/?* || ( "$node_boot_tmp" != / && "$BASE" == "$node_boot_tmp"/?* ) ]]; then
    blocked base_outside_srv_or_tmpdir
  fi
  readonly SERVICE_USER BASE
  as_service=(sudo -u "$SERVICE_USER")
fi
[[ -z "${NODE_BOOT_PROJECT+x}" || "$NODE_BOOT_PROJECT" =~ ^[a-z0-9][a-z0-9_-]{0,47}$ ]] || blocked invalid_project
for node_boot_port in NODE_BOOT_PG_PORT NODE_BOOT_PLATFORM_PORT NODE_BOOT_GAME_PORT NODE_BOOT_PVP_GAME_PORT; do
  [[ -z "${!node_boot_port+x}" || ( "${!node_boot_port}" =~ ^[1-9][0-9]{3,4}$ && "${!node_boot_port}" -le 65535 ) ]] \
    || blocked "invalid_port_${node_boot_port,,}"
done
# The native Platform lifecycle reads the game port from the environment (prepare.py route).
export NODE_BOOT_GAME_PORT="${NODE_BOOT_GAME_PORT:-17181}"
node_boot_game_port="${NODE_BOOT_GAME_PORT:-17181}"
# Port zero lets the real listener bind atomically and report its assigned port.
PVP_GAME_PORT="${NODE_BOOT_PVP_GAME_PORT:-0}"
if [[ -n "${NODE_BOOT_PVP_GAME_PORT+x}" ]] && (( PVP_GAME_PORT == node_boot_game_port
  || PVP_GAME_PORT == ${NODE_BOOT_PG_PORT:-15433}
  || PVP_GAME_PORT == ${NODE_BOOT_PLATFORM_PORT:-18463} )); then
  blocked invalid_port_node_boot_pvp_game_port
fi
# NODE_BOOT_KEEP_STACK=1 leaves the stack up after the seam stage; NODE_BOOT_REUSE_STACK=1
# reruns only the seam stage against it, =teardown removes it. Local development only.
NODE_BOOT_KEEP_STACK="${NODE_BOOT_KEEP_STACK:-0}"
NODE_BOOT_REUSE_STACK="${NODE_BOOT_REUSE_STACK:-0}"
case "$NODE_BOOT_KEEP_STACK/$NODE_BOOT_REUSE_STACK" in
  0/0) ;;
  1/0|0/1|0/teardown)
    if [[ "${CI:-}" == true || -n "${GITHUB_ACTIONS:-}" ]]; then
      blocked stack_reuse_is_local_only
    fi ;;
  *) blocked invalid_stack_reuse_mode ;;
esac


if [[ "$NODE_BOOT_UNPRIVILEGED" == 1 && "$NODE_BOOT_KEEP_STACK/$NODE_BOOT_REUSE_STACK" != 0/0 ]]; then
  blocked unprivileged_requires_disposable_stack
fi

GAME_SOURCE="$(git rev-parse --show-toplevel)"
# The separately pinned portal-rs lane owns only Platform lifecycle and its stages.
# A fixed repository path prevents an environment variable from sourcing arbitrary code.
case "${NODE_BOOT_LIFECYCLE:-}" in
  ''|native_reference)
    NODE_BOOT_LIFECYCLE=native_reference
    source "$GAME_SOURCE/tools/qualification/game_platform/lifecycle.sh"
    ;;
  game_platform)
    [[ "$NODE_BOOT_UNPRIVILEGED" != 1 ]] || blocked unprivileged_requires_qualification_spawn
    # shellcheck source=tools/qualification/game_platform/lifecycle.sh
    source "$GAME_SOURCE/tools/qualification/game_platform/lifecycle.sh"
    game_platform_validate
    ;;
  *) blocked unknown_lifecycle ;;
esac
programs=(docker python3 node openssl cargo setsid timeout)
if [[ "$NODE_BOOT_UNPRIVILEGED" != 1 ]]; then
  programs+=(sudo psql)
fi
for program in "${programs[@]}"; do
  command -v "$program" >/dev/null 2>&1 || blocked "missing_binary_$program"
done
NODE_BOOT_PLATFORM_PIN="$PLATFORM_SHA"
NODE_BOOT_TOPOLOGY="$TOPOLOGY_REVISION"
if [[ "${NODE_BOOT_LIFECYCLE:-}" == game_platform || "${NODE_BOOT_LIFECYCLE:-}" == native_reference ]]; then
  # portal-rs pin is owned by game_platform/lifecycle.sh (includes Platform #1833).
  NODE_BOOT_PLATFORM_PIN="$GAME_PLATFORM_SHA"
  NODE_BOOT_TOPOLOGY=portal-rs-game-platform-v1
fi
readonly NODE_BOOT_PLATFORM_PIN NODE_BOOT_TOPOLOGY
export NODE_BOOT_PROFILE="${NODE_BOOT_PROFILE:-sorcerer}"
case "$NODE_BOOT_PROFILE" in
  explorer|knight|paladin|sorcerer|druid|monk) ;;
  *) blocked invalid_qualification_profile ;;
esac
# Optional full spell input uses this same disposable topology and admission path.
NODE_BOOT_SPELLS="${NODE_BOOT_SPELLS:-0}"
case "$NODE_BOOT_SPELLS" in
  0|1) ;;
  *) blocked invalid_spell_mode ;;
esac
# Keep every fixture-only transport/door assertion intact in its own disposable pass.
NODE_BOOT_WORLD="${NODE_BOOT_WORLD:-1}"
case "$NODE_BOOT_WORLD" in 0|1) ;; *) blocked invalid_world_mode ;; esac
NODE_BOOT_D150_LEGACY="${NODE_BOOT_D150_LEGACY:-0}"
case "$NODE_BOOT_D150_LEGACY" in
  0) ;;
  1)
    if [[ "$NODE_BOOT_LIFECYCLE/$NODE_BOOT_WORLD/$NODE_BOOT_SPELLS/$NODE_BOOT_KEEP_STACK/$NODE_BOOT_REUSE_STACK" != native_reference/1/0/0/0 \
      || -n "${NODE_BOOT_E2E_ONLY:-}" || "${CI:-}" == true || -n "${GITHUB_ACTIONS:-}" ]]; then
      blocked d150_requires_disposable_local_world
    fi
    NODE_BOOT_SKIP_BASIC=1
    ;;
  *) blocked invalid_d150_mode ;;
esac
# Give the journey runner the same parsed range used by the fixture and verifier.
node_boot_row_selection() { # batch|w11|w19a
  python3 - "$1" "${OTERYN_E2E_ROW_BATCH-0:15}" "${NODE_BOOT_E2E_ONLY:-}" <<'PY_ROW_SELECTION'
import os
import re
import struct
import sys

def env_text(value, default):
    try:
        return os.fsencode(value).decode("utf-8")
    except UnicodeDecodeError:
        # Rust env::var treats non-Unicode values as unset at this caller.
        return default

mode, raw_batch, raw_groups = sys.argv[1:]
batch = env_text(raw_batch, "0:15")
usize_max = (1 << (8 * struct.calcsize("P"))) - 1
if batch == "all":
    start, length = 0, usize_max
else:
    # Match Rust's unsigned decimal parser, including one optional leading +.
    match = re.fullmatch(r"\+?([0-9]+):\+?([0-9]+)", batch)
    if not match:
        sys.exit(0)
    digits = tuple(part.lstrip("0") or "0" for part in match.groups())
    if any(len(part) > len(str(usize_max)) for part in digits):
        sys.exit(0)
    start, length = map(int, digits)
    if max(start, length) > usize_max:
        sys.exit(0)

if mode == "batch":
    print(batch if batch == "all" else f"{start}:{length}")
else:
    groups = env_text(raw_groups, "").strip()
    if not groups or "rows" in (group.strip() for group in groups.split(",")):
        # Indices passed to e2e_row_selected in the Rust journeys.
        rows = ((14, "W23.full"),) if mode == "w23" else ((22, "W11.full"),) if mode == "w11" else ((12, "W19a.full"), (216, "W19a.client"))
        for index, row in rows:
            if index >= start and index - start < length:
                print(row)
PY_ROW_SELECTION
}


NODE_BOOT_WORLD_PROFILE="${NODE_BOOT_WORLD_PROFILE:-town}"
case "$NODE_BOOT_WORLD_PROFILE" in
  # Real Thais/town outskirts and the default-start and seller regions.
  town) WORLD_REGIONS="$(<"$GAME_SOURCE/tools/qualification/node_boot/town-regions.txt")" ;;
  quests) WORLD_REGIONS='125,121;126,124;126,125;126,126;126,127;127,123;127,125;127,126;127,127;128,122;128,125;128,126;128,128;129,123;129,124;129,126;129,127;130,126;132,125;133,123;133,124' ;;
  *) blocked invalid_world_profile ;;
esac
# Extend only the indexed W11 run with its published contacts and boss cells.
w11_rows=""
if [[ "$NODE_BOOT_WORLD" == 1 && "$NODE_BOOT_SPELLS" == 0 ]]; then
  w11_rows="$(node_boot_row_selection w11)"
  if [[ "$NODE_BOOT_WORLD_PROFILE" == town && -n "$(node_boot_row_selection w23)" ]]; then
    WORLD_REGIONS+=';125,121'
  fi
fi
if [[ -n "$w11_rows" ]]; then
  WORLD_REGIONS+=";$(<"$GAME_SOURCE/tools/qualification/node_boot/w11-regions.txt")"
fi
case "${NODE_BOOT_SOULPIT:-0}" in
  0) ;;
  1) [[ ";$WORLD_REGIONS;" == *";126,121;"* ]] || WORLD_REGIONS+=';126,121' ;;
  *) blocked invalid_soulpit_mode ;;
esac
node_boot_groups="${NODE_BOOT_E2E_ONLY:-}"
node_boot_groups=${node_boot_groups//[[:space:]]/}
# The NPC sweep uses authored placement cells in addition to the normal profile.
# Retain the town entry and existing qualification facts in the same bundle.
if [[ "$NODE_BOOT_WORLD" == 1 && ",${node_boot_groups}," == *,npc_sweep,* ]]; then
  WORLD_REGIONS="$(python3 - "$GAME_SOURCE" "$WORLD_REGIONS" "${OTERYN_E2E_NPC_SWEEP_BATCH:-0:3}" <<'PY_NPC_REGIONS'
import json
import re
import sys
from pathlib import Path

root, baseline, batch = sys.argv[1:]
if not re.fullmatch(r"[0-9]+:[0-9]+", batch):
    raise SystemExit("invalid NPC sweep batch")
start, length = map(int, batch.split(":"))
if not length:
    raise SystemExit("NPC sweep batch length must be positive")
root = Path(root)
index = json.loads((root / "content/world/npc-placements/index.json").read_text())
placements = sorted(
    (row["declaration"] for shard in index["shards"]
     for row in json.loads((root / shard).read_text())["records"]),
    key=lambda row: (row["npc"], row["identity"]["key"]),
)
regions = {tuple(map(int, region.split(","))) for region in baseline.split(";")}
npc_keys = set(sorted({row["npc"] for row in placements})[start:start + length])
selected = [row for row in placements if row["npc"] in npc_keys]
def add_region(cell):
    regions.add((cell["x"] // 256, cell["y"] // 256))

for row in selected:
    add_region(row["cell"])

def declarations(family):
    index = json.loads((root / "content" / family / "index.json").read_text())
    for shard in index["shards"]:
        for row in json.loads((root / shard).read_text())["records"]:
            yield row["declaration"]

travel_services = {
    service["key"]
    for npc in declarations("npcs/definitions") if npc["identity"]["key"] in npc_keys
    for service in npc["services"] if service["key"].startswith("oteryn:service.travel.")
}
for service in declarations("services/travel"):
    if service["identity"]["key"] in travel_services:
        for route in service["routes"]:
            add_region(route["destination"])
corrections = root / "crates/gameplay/content/src/content/npc_catalogue/travel_routes.json"
for route in json.loads(corrections.read_text()):
    if route["key"].split("/", 1)[0] in travel_services and not route["held"]:
        add_region(route)
print(";".join(f"{x},{y}" for x, y in sorted(regions)))
PY_NPC_REGIONS
)"
fi
readonly NODE_BOOT_WORLD_PROFILE WORLD_REGIONS w11_rows
# A kept or reused stack is one topology, so it never runs the separate basic pass.
# The game_platform lifecycle owns one Platform stack, so it never runs the basic pass either.
if [[ "$NODE_BOOT_UNPRIVILEGED" == 1 && -n "${NODE_BOOT_E2E_ONLY:-}" ]]; then
  NODE_BOOT_SKIP_BASIC=1
fi
if [[ "$NODE_BOOT_WORLD" == 1 && "$NODE_BOOT_SPELLS" == 0 && "${NODE_BOOT_SKIP_BASIC:-0}" != 1 \
  && "${NODE_BOOT_LIFECYCLE:-}" == native_reference \
  && "$NODE_BOOT_KEEP_STACK$NODE_BOOT_REUSE_STACK" == 00 ]]; then
  NODE_BOOT_WORLD=0 bash "$GAME_SOURCE/tools/qualification/node_boot/run.sh"
fi
if [[ "$NODE_BOOT_SPELLS" == 1 ]]; then NODE_BOOT_WORLD=0; fi
BOOTSTRAP_ACCOUNTS=("$ACCOUNT_ID" "$SECOND_ACCOUNT_ID")
if [[ "$NODE_BOOT_WORLD" == 1 ]]; then
  # Packet journeys may move, loot or kill their Characters before the required core runs.
  BOOTSTRAP_ACCOUNTS+=("$PACKET_ACCOUNT_ID" "$SECOND_PACKET_ACCOUNT_ID" "${EXTRA_WORLD_ACCOUNTS[@]}" "$LIGHT_ACCOUNT_ID" "$W10_ACCOUNT_ID" "$C16C_ACCOUNT_ID" "$G17_ACCOUNT" "$G01_ACCOUNT" "$G23_ACCOUNT" "$C11_ACCOUNT_ID" "$P04_ACCOUNT_ID" "$P04_399_ACCOUNT_ID" "$P04_400_ACCOUNT_ID" "$C06_CASTER_ACCOUNT" "$C06_PEER_ACCOUNT" "$C12_MONK_ACCOUNT" "$C05_EXIVA_ACCOUNT" "$C05_TARGET_ACCOUNT" "$C20D_ACCOUNT" "$E03_CLIENT_ACCOUNT" "$I08_ACCOUNT" "$C20B_ACCOUNT")
  [[ -z "$w11_rows" ]] || BOOTSTRAP_ACCOUNTS+=("$W11_ACCOUNT_ID")
fi
readonly BOOTSTRAP_ACCOUNTS
source "$GAME_SOURCE/tools/qualification/node_boot/activation_wait.sh"
NODE_ACTIVATION_WAIT_SECONDS="$(node_activation_wait_seconds "$NODE_BOOT_WORLD" "$NODE_BOOT_SPELLS")"
if [[ "$NODE_BOOT_WORLD" == 1 && ",${node_boot_groups}," == *,npc_sweep,* ]] &&
  (( NODE_ACTIVATION_WAIT_SECONDS < 300 )); then
  NODE_ACTIVATION_WAIT_SECONDS=300
fi
NODE_GAMEPLAY_ENV=()
NODE_NPC_ARGS=()
if [[ "$NODE_BOOT_SPELLS" == 1 || "$NODE_BOOT_WORLD" == 1 ]]; then
  # Default: the canonical imported book. The r21 reference artifact stays selectable explicitly.
  NODE_BOOT_SPELL_MANIFEST="${NODE_BOOT_SPELL_MANIFEST:-$GAME_SOURCE/content/spells.manifest.json}"
  NODE_BOOT_SPELL_MANIFEST="$(realpath -e -- "$NODE_BOOT_SPELL_MANIFEST" 2>/dev/null)" || blocked spell_manifest_missing
  [[ -f "$NODE_BOOT_SPELL_MANIFEST" ]] || blocked spell_manifest_missing
  # The staging root is the repository root: the manifest keeps its repository-relative path.
  [[ "$NODE_BOOT_SPELL_MANIFEST" == "$GAME_SOURCE"/* ]] || blocked spell_manifest_outside_repository
  NODE_BOOT_SPELL_MANIFEST_REL="${NODE_BOOT_SPELL_MANIFEST#"$GAME_SOURCE"/}"
fi
# ADMIT-CAP-1: the entry-room seam stages run against a Channel that requires LOGOUT_V1 (21)
# and prove the owner's capability refusals; the spell scenarios declare no required set.
NODE_REQUIRED_CAPABILITIES='[21]'
if [[ "$NODE_BOOT_WORLD" == 1 ]]; then
  # The real bundle offers map interaction, map view and spatial fields, whose
  # mandatory floor must be declared as well as the existing logout requirement.
  NODE_REQUIRED_CAPABILITIES='[11,18,21,30]'
elif [[ "$NODE_BOOT_SPELLS" == 1 ]]; then
  NODE_REQUIRED_CAPABILITIES='[]'
fi
platform_source_override="${PLATFORM_SOURCE:-}"
PLATFORM_SOURCE="${PLATFORM_SOURCE:-$GAME_SOURCE/_platform}"
clone_platform=0
if [[ "$NODE_BOOT_UNPRIVILEGED" == 1 && -z "$platform_source_override" &&
  ! -e "$PLATFORM_SOURCE" && ! -L "$PLATFORM_SOURCE" ]]; then
  clone_platform=1
elif [[ "$(git -C "$PLATFORM_SOURCE" rev-parse HEAD 2>/dev/null)" != "$NODE_BOOT_PLATFORM_PIN" ]]; then
  blocked exact_platform_checkout_missing
fi
readonly SPAWN_PROOF=node::serve::qualification_fixture::tests::qualification_spawn_transaction_returns_pool_and_bounds_backend
NODE_SPAWN_FEATURES=(--features qualification-spawn)
if [[ "$NODE_BOOT_UNPRIVILEGED" == 1 ]]; then
  [[ -z "${NODE_BOOT_PREBUILT_DIR:-}" ]] || blocked unprivileged_requires_local_game_build
  NODE_SPAWN_FEATURES=(--features qualification-unprivileged)
  work_parent="$(realpath -e -- "${RUNNER_TEMP:-/tmp}")" || blocked unprivileged_work_ancestor_not_owned
  [[ -d "$work_parent" ]] || blocked unprivileged_work_ancestor_not_owned
  [[ "$work_parent" != /srv && "$work_parent" != /srv/* ]] || blocked unprivileged_work_under_srv
  # game-ops checks the full state-directory path, including its root.
  ancestor="$work_parent"
  while :; do
    owner="$(stat -c %u -- "$ancestor")" || blocked unprivileged_work_ancestor_not_owned
    [[ "$owner" == 0 || "$owner" == "$EUID" ]] || blocked unprivileged_work_ancestor_not_owned
    [[ "$ancestor" != / ]] || break
    ancestor="${ancestor%/*}"
    ancestor="${ancestor:-/}"
  done
  command -v npm >/dev/null 2>&1 || blocked missing_binary_npm
fi
if [[ "$clone_platform" == 1 ]]; then
  git clone --depth 1 --revision "$NODE_BOOT_PLATFORM_PIN" \
    https://github.com/Oteryn/Oteryn-Platform.git "$PLATFORM_SOURCE" || blocked platform_clone_failed
  [[ "$(git -C "$PLATFORM_SOURCE" rev-parse HEAD 2>/dev/null)" == "$NODE_BOOT_PLATFORM_PIN" ]] \
    || blocked exact_platform_checkout_missing
fi
NODE_BOOT_LIBTEST=""
WORLD_COMPILER=(cargo +1.100.1 run --locked --release -p oteryn-world-bundle-compiler --)
if [[ "$NODE_BOOT_REUSE_STACK" == 0 ]]; then
  # The qualification clock is available only in disposable World runs.
  NODE_CLOCK_FEATURES=()
  export OTERYN_NODE_BOOT_REAL_CLOCK="${OTERYN_NODE_BOOT_REAL_CLOCK:-0}"
  case "$OTERYN_NODE_BOOT_REAL_CLOCK" in
    0|1) ;;
    *) blocked invalid_real_clock_mode ;;
  esac
  variant=qualification-spawn
  if [[ "$NODE_BOOT_LIFECYCLE" == game_platform ]]; then
    NODE_SPAWN_FEATURES=()
    variant=default
  fi
  if [[ "$NODE_BOOT_WORLD" == 1 && "$OTERYN_NODE_BOOT_REAL_CLOCK" == 0 ]]; then
    NODE_CLOCK_FEATURES=(--features qualification-clock)
    variant=qualification-clock
  fi
  TARGET="${CARGO_TARGET_DIR:-$GAME_SOURCE/target}/debug"
  if [[ -n "${NODE_BOOT_PREBUILT_DIR:-}" ]]; then
    prebuilt="$GAME_SOURCE/tools/qualification/node_boot/prebuilt.py"
    if ! python3 "$prebuilt" verify "$variant" "$NODE_BOOT_PREBUILT_DIR"; then
      blocked invalid_prebuilt_game_artifact
    fi
    TARGET="$(realpath -e -- "$NODE_BOOT_PREBUILT_DIR/$variant")"
    NODE_BOOT_LIBTEST="$TARGET/node-boot-libtest"
    if [[ "$NODE_BOOT_LIFECYCLE" == native_reference ]] &&
      ! "$NODE_BOOT_LIBTEST" --list --exact "$SPAWN_PROOF" | grep -Fx "$SPAWN_PROOF: test" >/dev/null; then
      blocked prebuilt_qualification_spawn_missing
    fi
    if [[ "$NODE_BOOT_WORLD" == 1 ]]; then
      if ! python3 "$prebuilt" verify world-compiler "$NODE_BOOT_PREBUILT_DIR"; then
        blocked invalid_prebuilt_world_compiler
      fi
      compiler_dir="$(realpath -e -- "$NODE_BOOT_PREBUILT_DIR/world-compiler")"
      WORLD_COMPILER=("$compiler_dir/oteryn-world-bundle-compiler")
    fi
  fi
fi
if [[ "$NODE_BOOT_SPELLS" == 1 && "$NODE_BOOT_REUSE_STACK" == 0 ]]; then
  # Execute the existing compile/decode/stage qualification before creating services.
  RUST_MIN_STACK="${RUST_MIN_STACK:-16777216}" \
    bash "$GAME_SOURCE/tools/qualification/spells/run.sh" map "$NODE_BOOT_SPELL_MANIFEST"
fi

if [[ "$NODE_BOOT_UNPRIVILEGED" == 1 ]]; then
  WORK="$(mktemp -d "${work_parent%/}/node-boot.XXXXXX")"
  BASE="$WORK/deploy"
else
  WORK="$(mktemp -d "${RUNNER_TEMP:-/tmp}/node-boot.XXXXXX")"
fi
readonly BASE PVP_BASE="$BASE/pvp"
if [[ "$NODE_BOOT_SPELLS" == 1 || "$NODE_BOOT_WORLD" == 1 ]]; then
  NODE_GAMEPLAY_ENV=("OTERYN_NATIVE_GAMEPLAY_MANIFEST=$BASE/gameplay/$NODE_BOOT_SPELL_MANIFEST_REL")
fi
if [[ "$NODE_BOOT_WORLD" == 1 && "$NODE_BOOT_SPELLS" == 0 ]]; then
  NODE_GAMEPLAY_ENV+=("OTERYN_QUALIFICATION_ARMOR_BLOCKS=1")
fi
node_log="$WORK/node.log"
failed_node_log="$WORK/failed-node.log"
WP5_PKI="$WORK/pki"
WP5_SCRATCH="$WORK/scratch"
mkdir -p "$WP5_PKI" "$WP5_SCRATCH"
WP5_PORT="${NODE_BOOT_PLATFORM_PORT:-18463}"
WP5_PROJECT="${NODE_BOOT_PROJECT:-nodeboot${GITHUB_RUN_ID:-local}${GITHUB_RUN_ATTEMPT:-1}}"
WP5_DB_PASSWORD="$(openssl rand -hex 24)"
WP5_DB_ROOT_PASSWORD="$(openssl rand -hex 24)"
WP5_APP_KEY="base64:$(openssl rand -base64 32 | tr -d '\n')"
WP5_TOPOLOGY_REVISION="$TOPOLOGY_REVISION"
WP5_FSYNC_FAULT=none
export GAME_SOURCE PLATFORM_SOURCE WP5_PKI WP5_SCRATCH WP5_PORT WP5_PROJECT
export WP5_DB_PASSWORD WP5_DB_ROOT_PASSWORD WP5_APP_KEY WP5_TOPOLOGY_REVISION WP5_FSYNC_FAULT
if [[ "$NODE_BOOT_UNPRIVILEGED" == 1 ]]; then
  WP5_PROJECT="${WP5_PROJECT}-${WORK##*.}"
  WP5_PROJECT="${WP5_PROJECT,,}"
fi
PG_CONTAINER="${WP5_PROJECT}-postgres"
PG_PORT="${NODE_BOOT_PG_PORT:-15433}"
PG_ADMIN_PASSWORD="$(openssl rand -hex 24)"
CONTROL_PASSWORD="$(openssl rand -hex 24)"
RUNTIME_PASSWORD="$(openssl rand -hex 24)"
NODE_PID=""
RUNTIME_DIAGNOSTICS_PID=""
PVP_RUNTIME_DIAGNOSTICS_PID=""
ACTIVE_STAGE=setup
# Redacted PostgreSQL samples and stage dumps (pg_observe.py); kept with node.log on failure.
PG_OBS="$WORK/postgres"
PG_SAMPLER_PID=""
STACK_KEPT=0
node_seasonal_fixture=""
kept_seasonal_fixture=""
REUSE_STATE="${TMPDIR:-/tmp}/node-boot-reuse-$WP5_PROJECT.env"
if [[ "$NODE_BOOT_REUSE_STACK" != 0 ]]; then
  rm -rf -- "$WORK"
  # Owner-only state from the NODE_BOOT_KEEP_STACK run; it holds the disposable stack's secrets.
  if [[ ! -f "$REUSE_STATE" || -L "$REUSE_STATE" || ! -O "$REUSE_STATE" || "$(stat -c %a "$REUSE_STATE")" != 600 ]]; then
    echo 'NODE_BOOT_RESULT=BLOCKED reason=kept_stack_state_missing'; exit 2
  fi
  # shellcheck source=/dev/null
  source "$REUSE_STATE"
  if [[ "${kept_mode:-}" != "$NODE_BOOT_WORLD/$NODE_BOOT_SPELLS/${NODE_BOOT_GAME_PORT:-17181}" ]]; then
    echo 'NODE_BOOT_RESULT=BLOCKED reason=kept_stack_mode_mismatch'; exit 2
  fi
  if [[ "$NODE_BOOT_REUSE_STACK" == 1 ]]; then
    if [[ "$NODE_BOOT_WORLD" == 1 ]] && ! python3 - "${NODE_BOOT_E2E_ONLY:-}" <<'PY_REUSED_GROUPS'
import os
import sys

try:
    selection = os.fsencode(sys.argv[1]).decode("utf-8").strip()
except UnicodeDecodeError:
    sys.exit(1)
sys.exit(0 if selection and "mp" not in (group.strip() for group in selection.split(",")) else 1)
PY_REUSED_GROUPS
    then
      echo 'NODE_BOOT_RESULT=BLOCKED reason=mp_requires_fresh_stack'; exit 2
    fi
    if [[ "$NODE_BOOT_WORLD" == 1 && ( "${kept_world_profile:-}" != "$NODE_BOOT_WORLD_PROFILE"
      || "${kept_world_regions:-}" != "$WORLD_REGIONS" ) ]]; then
      blocked kept_stack_world_regions_mismatch
    fi
    if [[ "$(docker inspect -f '{{.State.Running}}' "$PG_CONTAINER" 2>/dev/null)" != true ]] \
      || ! sudo kill -0 "$NODE_PID" 2>/dev/null || ! sudo test -S "$BASE/run/control.sock"; then
      echo 'NODE_BOOT_RESULT=BLOCKED reason=kept_stack_not_running'; exit 2
    fi
    if [[ "$NODE_BOOT_WORLD" == 1 ]]; then
      export NODE_BOOT_E2E_ONLY OTERYN_E2E_ROW_BATCH
      premium_required="$(python3 "$GAME_SOURCE/tools/qualification/node_boot/row_selection.py")" ||
        blocked kept_stack_row_selection_failed
      if [[ "$premium_required" == 1 ]] &&
        ! sudo grep -Fxq 'activation_id = "node-boot-fixture-premium"' "$BASE/node/node.toml"; then
        echo 'NODE_BOOT_RESULT=BLOCKED reason=kept_stack_missing_premium_activation'; exit 2
      fi
    fi
    if [[ -n "${NODE_BOOT_PVP_GAME_PORT+x}" && "${kept_pvp_port:-0}" != "$PVP_GAME_PORT" ]]; then
      echo 'NODE_BOOT_RESULT=BLOCKED reason=kept_stack_mode_mismatch'; exit 2
    fi
    PVP_GAME_PORT="${kept_pvp_port:-$PVP_GAME_PORT}"
    STACK_KEPT=1
  fi
fi

# Seed only this run's extra synthetic accounts through the same portal binary
# and disposable environment as the upstream harness and composition.py.
seed_mp_accounts() {
  python3 - "$WORK" "$PVP_WORLD_ID" "$C06_CASTER_ACCOUNT,$C06_PEER_ACCOUNT,$C12_MONK_ACCOUNT" "${PVP_ACCOUNT_IDS[@]}" "${BOOTSTRAP_ACCOUNTS[@]:4}" <<'PY_MP_SEED'
import json
from pathlib import Path
import secrets
import subprocess
import sys

work = Path(sys.argv[1])
world, grant_accounts, *accounts = sys.argv[2:]
grant_accounts = set(grant_accounts.split(","))
env = json.loads((work / "portal/secrets/env.json").read_text())
binary = json.loads((work / "identity.json").read_text())["portal_binary"]

def seed(entity, args):
    try:
        subprocess.run([binary, "seed", entity, json.dumps(args)], env=env,
                       capture_output=True, timeout=20, check=True)
    except (OSError, subprocess.SubprocessError):
        raise SystemExit(f"node_boot_mp_seed_failed entity={entity}") from None

seed("world", {"worldId": world, "name": "Open PvP", "region": "local"})
row_accounts = {}
for account in accounts:
    credentials = {"email": f"nb-{account}@example.invalid", "password": secrets.token_urlsafe(48)}
    seed("account", {"accountId": account, **credentials})
    if account in grant_accounts:
        row_accounts[account] = credentials
(work / "row-accounts.json").write_text(json.dumps(row_accounts))
PY_MP_SEED
}

result=NODE_BOOT_FAIL
compose() {
  docker compose --project-name "$WP5_PROJECT" --file "$GAME_SOURCE/$COMPOSE_FILE" \
    --file "$GAME_SOURCE/$COMPOSE_S3B" --file "$GAME_SOURCE/$COMPOSE_OVERLAY" "$@"
}
psql_admin() {
  local -a command=(docker exec -i)
  if [[ -n "${readback_seconds:-}" ]]; then
    # Bound both Docker on the host and the query if its client disappears.
    command=(timeout -s KILL "${readback_seconds}s" docker exec -i
      -e "PGCONNECT_TIMEOUT=$readback_seconds" -e "PGOPTIONS=-c statement_timeout=${readback_seconds}s")
  fi
  "${command[@]}" "$PG_CONTAINER" psql -v ON_ERROR_STOP=1 -qAt -U oteryn_node_boot_admin -d "$1" "${@:2}"
}
evidence() { printf 'NODE_BOOT_EVIDENCE %s\n' "$*"; }
install_owned() {
  local owner=$1
  shift
  if [[ "$NODE_BOOT_UNPRIVILEGED" == 1 ]]; then
    install "$@"
  elif [[ "$owner" == *:* ]]; then
    sudo install -o "${owner%:*}" -g "${owner#*:}" "$@"
  else
    sudo install -o "$owner" "$@"
  fi
}
node_signal() {
  if [[ "$NODE_BOOT_UNPRIVILEGED" == 1 ]]; then
    python3 -B - "$GAME_SOURCE/tools/qualification/node_boot" "$WORK/node-pids/$2" "$1" <<'PY_SIGNAL'
from pathlib import Path
import signal
import sys

sys.path.insert(0, sys.argv[1])
from signal_node import signal_node

signals = {"-0": 0, "-TERM": signal.SIGTERM, "-KILL": signal.SIGKILL}
sys.exit(signal_node(Path(sys.argv[2]), signals[sys.argv[3]]))
PY_SIGNAL
  else
    sudo kill "$@"
  fi
}
fail() { echo "NODE_BOOT_FAILURE $*"; return 1; }
stop_runtime_diagnostics() {
  local pid
  for pid in "$RUNTIME_DIAGNOSTICS_PID" "${PVP_RUNTIME_DIAGNOSTICS_PID:-}"; do
    [[ -n "$pid" ]] || continue
    kill -TERM "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  done
  RUNTIME_DIAGNOSTICS_PID=""
  PVP_RUNTIME_DIAGNOSTICS_PID=""
}
pg_observe() { python3 "$GAME_SOURCE/tools/qualification/node_boot/pg_observe.py" "$@" --container "$PG_CONTAINER" --user oteryn_node_boot_admin --database oteryn_node_boot; }
start_pg_sampler() {
  mkdir -p "$PG_OBS"
  # Start python3 itself in the background, not a subshell running pg_observe:
  # $! must be the sampler so stop_pg_sampler's SIGTERM reaches it. A shell
  # wrapper died on SIGTERM and left the sampler polling forever with the run's
  # stdout open, so the caller's `run.sh | tee` never saw EOF and the step hung
  # after NODE_BOOT_RESULT until the job timeout. Its stdout is not the run's pipe.
  python3 "$GAME_SOURCE/tools/qualification/node_boot/pg_observe.py" sample --out "$PG_OBS/activity.log" \
    --container "$PG_CONTAINER" --user oteryn_node_boot_admin --database oteryn_node_boot \
    < /dev/null > /dev/null 2>> "$PG_OBS/sampler.err" &
  PG_SAMPLER_PID=$!
}
stop_pg_sampler() {
  [[ -z "${PG_SAMPLER_PID:-}" ]] || {
    kill -TERM "$PG_SAMPLER_PID" 2>/dev/null || true
    wait "$PG_SAMPLER_PID" 2>/dev/null || true
    PG_SAMPLER_PID=""
  }
}
pg_observability_dump() { # stage exit: statements, lock waits and slow statements of the stage
  [[ -n "${PG_SAMPLER_PID:-}" ]] || return 0
  local verbose=()
  [[ $2 == 0 ]] || verbose=(--verbose)
  pg_observe dump --stage "$1" --dir "$PG_OBS" --activity "$PG_OBS/activity.log" "${verbose[@]}" || true
}
save_reuse_state() { # the seam stage's inputs, for NODE_BOOT_REUSE_STACK=1
  local names=(WORK node_log failed_node_log WP5_PKI WP5_SCRATCH WP5_PORT WP5_DB_PASSWORD WP5_DB_ROOT_PASSWORD
    WP5_APP_KEY PG_PORT PG_ADMIN_PASSWORD CONTROL_PASSWORD RUNTIME_PASSWORD ADMIN_URL FRESH_SEED_HEX
    RECOVERY_SEED_HEX MAP_REVISION NODE_PID NODE_CLOCK_FEATURES NODE_SPAWN_FEATURES NODE_GAMEPLAY_ENV PG_OBS)
  if [[ "${NODE_BOOT_LIFECYCLE:-}" == native_reference ]]; then
    names+=(GP_HARNESS_PID GP_PG_CONTAINER WP5_SERVER_NAME WP5_SOURCE_AUTHORITY WP5_ROUTE_REVISION)
  fi
  [[ -z "${OTERYN_QUALIFICATION_CLOCK_FILE:-}" ]] || names+=(OTERYN_QUALIFICATION_CLOCK_FILE)
  ( umask 077
    { declare -p "${names[@]}"
      printf 'kept_pvp_port=%q\n' "$PVP_GAME_PORT"
      printf 'kept_mode=%q\n' "$NODE_BOOT_WORLD/$NODE_BOOT_SPELLS/${NODE_BOOT_GAME_PORT:-17181}"
      printf 'kept_seasonal_fixture=%q\n' "${node_seasonal_fixture:-}"
      printf 'kept_world_profile=%q\n' "$NODE_BOOT_WORLD_PROFILE"
      printf 'kept_world_regions=%q\n' "$WORLD_REGIONS"
    } > "$REUSE_STATE" )
  STACK_KEPT=1
}
interrupted() {
  result=NODE_BOOT_FAIL
  evidence "interrupted signal=$1 stage=$ACTIVE_STAGE world_bundle=$NODE_BOOT_WORLD"
  exit "$2"
}
report_holder_tag_summary() {
  # Prefer the node's exact totals. A live failure snapshot can use completed windows.
  [[ -r $1 ]] || return 0
  awk '
    / event=holder_tag_(summary|window) tag=/ {
      for (i = 1; i <= NF; i++) {
        if ($i ~ /^event=holder_tag_/) break
      }
      tag = substr($(i + 1), 5)
      if ($i == "event=holder_tag_summary") {
        summary[tag] = $(i + 1) " " $(i + 2) " " $(i + 3) " " $(i + 4) " " $(i + 5)
      } else {
        passes[tag] += substr($(i + 2), 8)
        refused[tag] += substr($(i + 3), 9)
        held[tag] += substr($(i + 4), 9)
        top = substr($(i + 5), 8) + 0
        if (top > max[tag]) max[tag] = top
      }
    }
    END {
      for (tag in summary) print "HOLDER_TAG_SUMMARY " summary[tag]
      for (tag in passes) {
        if (!(tag in summary))
          printf "HOLDER_TAG_SUMMARY tag=%s passes=%d refused=%d held_ms=%d max_ms=%d source=completed_windows\n", tag, passes[tag], refused[tag], held[tag], max[tag]
      }
    }
  ' "$1" | sort
}
cleanup() {
  local rc=$?
  trap - EXIT INT TERM
  set +e
  # Flush the independent reader before either the server or its private log is removed.
  stop_runtime_diagnostics
  stop_pg_sampler
  if [[ ${STACK_KEPT:-0} == 1 ]]; then
    evidence "stack=kept project=$WP5_PROJECT rerun=NODE_BOOT_REUSE_STACK=1 remove=NODE_BOOT_REUSE_STACK=teardown"
  else
    if [[ "${NODE_BOOT_UNPRIVILEGED:-0}" == 1 ]]; then
      local pid_file pid attempt
      for pid_file in "$WORK"/node-pids/*; do
        [[ -f "$pid_file" ]] || continue
        pid="${pid_file##*/}"
        node_signal -TERM "$pid" 2>/dev/null || continue
        for attempt in {1..20}; do
          node_signal -0 "$pid" 2>/dev/null || break
          sleep 0.1
        done
        node_signal -KILL "$pid" 2>/dev/null || true
      done
    else
      [[ -z "$NODE_PID" ]] || sudo kill -TERM "$NODE_PID" 2>/dev/null || true
      sudo pkill -TERM -u "$SERVICE_USER" 2>/dev/null || true
    fi
    if [[ "${NODE_BOOT_LIFECYCLE:-}" == game_platform || "${NODE_BOOT_LIFECYCLE:-}" == native_reference ]]; then
      game_platform_cleanup
    else
      compose down --volumes --remove-orphans --timeout 15 >/dev/null 2>&1 || true
    fi
    docker rm --force --volumes "$PG_CONTAINER" >/dev/null 2>&1 || true
    if [[ "${NODE_BOOT_UNPRIVILEGED:-0}" != 1 ]]; then
      sudo rm -rf "$BASE" || true
      [[ -z "${REUSE_STATE:-}" ]] || rm -f -- "$REUSE_STATE"
    fi
  fi
  if [[ -r "$node_log" && ${STATUS[graceful_shutdown]:-} != PASS ]]; then
    report_holder_tag_summary "$node_log"
  fi
  if [[ $rc != 0 && -n "${NODE_BOOT_FAILURE_LOG_DIR:-}" ]]; then
    mkdir -p "$NODE_BOOT_FAILURE_LOG_DIR"
    if [[ -f "$failed_node_log" ]]; then
      cp "$failed_node_log" "$NODE_BOOT_FAILURE_LOG_DIR/node.log"
    elif [[ -f "$node_log" ]]; then
      cp "$node_log" "$NODE_BOOT_FAILURE_LOG_DIR/node.log"
    fi
    [[ ! -f "$WORK/pvp-node.log" ]] || cp "$WORK/pvp-node.log" "$NODE_BOOT_FAILURE_LOG_DIR/pvp-node.log"
    # The basic and World passes share the directory; each keeps its own PostgreSQL record.
    [[ ! -d "${PG_OBS:-}" ]] || cp -R "$PG_OBS" "$NODE_BOOT_FAILURE_LOG_DIR/postgres-world$NODE_BOOT_WORLD-spells$NODE_BOOT_SPELLS"
  fi
  if [[ "${NODE_BOOT_UNPRIVILEGED:-0}" == 1 ]]; then
    rm -rf -- "$WORK"
  elif [[ ${STACK_KEPT:-0} != 1 ]]; then
    find "$WORK" -type f -delete 2>/dev/null || true
    find "$WORK" -depth -type d -empty -delete 2>/dev/null || true
  fi
  evidence "cleanup=complete"
  evidence "result_scope world_bundle=$NODE_BOOT_WORLD spells=$NODE_BOOT_SPELLS stage=$ACTIVE_STAGE exit=$rc"
  echo "NODE_BOOT_RESULT=$result${result_mode:-}"
  exit "$rc"
}
trap cleanup EXIT
trap 'interrupted INT 130' INT
trap 'interrupted TERM 143' TERM
if [[ "$NODE_BOOT_UNPRIVILEGED" == 1 ]]; then
  evidence "privilege=unprivileged isolation_checks=skipped"
  if [[ -n "${NODE_BOOT_FAILURE_LOG_DIR:-}" ]]; then
    mkdir -p -- "$NODE_BOOT_FAILURE_LOG_DIR"
  fi
  mkdir "$WORK/node-pids"
fi
if [[ "$NODE_BOOT_REUSE_STACK" == teardown ]]; then
  result=NODE_BOOT_TEARDOWN
  exit 0
fi
# A reused stack keeps its provisioning, characters and node: only the seam stage runs again.
write_node_config() { # launch-file
  # Pass the operator's text through the same root TOML key as a deployed node.
  : > "$WORK/node.toml"
  if [[ -n "${NODE_BOOT_SERVER_MOTD:-}" ]]; then
    python3 - "$NODE_BOOT_SERVER_MOTD" >> "$WORK/node.toml" <<'PY_MOTD'
import json
import sys

text = json.dumps(sys.argv[1], ensure_ascii=False).replace(chr(127), r"\u007f")
print(f"server_motd = {text}")
PY_MOTD
  fi
  cat >> "$WORK/node.toml" <<TOML
qualification_fixture = true
qualification_taming_account = "$SECOND_PACKET_ACCOUNT_ID"
[listener]
address = "127.0.0.1:${NODE_BOOT_GAME_PORT:-17181}"
entry_deadline_ms = 20000
max_connections = 256
max_handshake_units = 64
certificate_chain_file = "$BASE/node/secrets/gameplay.crt"
private_key_file = "$BASE/node/secrets/gameplay.key"
[scope]
world_id = "$WORLD_ID"
channel_id = "$CHANNEL_ID"
assignment_wait_ms = 120000
preproduction_actor_capacity = 131072
[database]
transport_ip = "127.0.0.1"
port = $PG_PORT
tls_server_name = "db.node-boot.test"
database = "oteryn_node_boot"
username = "nb_runtime"
password_file = "$BASE/node/secrets/pg-password"
root_ca_file = "$BASE/node/secrets/db-ca.pem"
holder_slot = 0
[character]
fence_directory = "$BASE/fence-parent/fence"
authority_scope_id = "character-primary"
issuer_identity = "game-ops"
[control]
socket_path = "$BASE/run/control.sock"
[readiness]
source_authority = "oteryn:runtime:node-boot"
route_revision = "route-s3b-1"
runtime_observation_revision = "runtime-1"
ruleset_revision = "rules-s3b-1"
content_revision = "s3b-content-1"
map_revision = "$MAP_REVISION"
world_policy_revision = "policy-s3b-1"
required_gameplay_capabilities = $NODE_REQUIRED_CAPABILITIES
offer_revision = "offer-s3b-1"
[platform]
source_authority = "platform"
endpoint = "127.0.0.1:$WP5_PORT"
peer_name = "source.test"
trust_roots_file = "$BASE/node/secrets/platform-roots.pem"
client_certificate_file = "$BASE/node/secrets/platform-client.crt"
client_key_file = "$BASE/node/secrets/platform-client.key"
descriptor_revision = 1
installed_at = $DESCRIPTOR_INSTALLED_AT
[platform.public_projections]
enabled = false
character_online_sessions_enabled = false
world_daily_kills_enabled = false
source_authority = "oteryn:game:primary"
client_certificate_file = "$BASE/node/secrets/public-projections.crt"
client_key_file = "$BASE/node/secrets/public-projections.key"
epoch_fence_file = "$BASE/public-projections/epoch-fence"
# The qualification Platform PKI does not issue a T94 producer identity.
[platform.world_event_outcomes]
enabled = false
[launch]
authorization_file = "$BASE/state/$1"
s2_authorization_file = "$BASE/state/s2-fresh-store.json"
TOML
  if [[ "$NODE_BOOT_WORLD" == 1 ]]; then
    python3 "$GAME_SOURCE/tools/qualification/node_boot/world_config.py" \
      "$PIN" "$BASE/world/world.otbundle" 32369 32238 7 >> "$WORK/node.toml"
    cat >> "$WORK/node.toml" <<TOML
[chat_relay]
keys_file = "$BASE/node/secrets/chat-relay.keys"
TOML
  fi
  if [[ "${NODE_BOOT_LIFECYCLE:-}" == game_platform || "${NODE_BOOT_LIFECYCLE:-}" == native_reference ]]; then
    game_platform_config "$WORK/node.toml"
  fi
  if [[ "$NODE_BOOT_WORLD" == 1 ]]; then
    local groups="${NODE_BOOT_E2E_ONLY:-}"
    case ",${groups//[[:space:]]/}," in
      ,,|*,rows,*)
        cat >> "$WORK/node.toml" <<'TOML'
[premium_activation]
activation_id = "node-boot-fixture-premium"
switch_over_us = 1
TOML
        ;;
    esac
  fi
  install_owned root -m 0644 "$WORK/node.toml" "$BASE/node/node.toml"
}

source "$GAME_SOURCE/tools/qualification/node_boot/stack.sh"
source "$GAME_SOURCE/tools/qualification/node_boot/runtime.sh"
source "$GAME_SOURCE/tools/qualification/node_boot/journeys.sh"
