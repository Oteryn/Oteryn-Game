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

readonly PLATFORM_SHA=08a8b85756b52dc248ec46e02a4402a4ff7dc82a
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
readonly W11_CLIENT_ACCOUNT=01934f10-7c00-7000-8000-00000000009e
readonly LIGHT_ACCOUNT_ID=01934f10-7c00-7000-8000-00000000000d
readonly EXTRA_WORLD_ACCOUNTS=(01934f10-7c00-7000-8000-000000000007 01934f10-7c00-7000-8000-000000000008 01934f10-7c00-7000-8000-000000000009 01934f10-7c00-7000-8000-00000000000a 01934f10-7c00-7000-8000-00000000000b 01934f10-7c00-7000-8000-00000000000c)
readonly C05_EXIVA_ACCOUNT=01934f10-7c00-7000-8000-00000000002b
readonly C05_TARGET_ACCOUNT=01934f10-7c00-7000-8000-00000000002c
readonly C06_CASTER_ACCOUNT=01934f10-7c00-7000-8000-000000000028
readonly C06_PEER_ACCOUNT=01934f10-7c00-7000-8000-000000000029
readonly C12_MONK_ACCOUNT=01934f10-7c00-7000-8000-00000000002a
readonly G13_MONK_ACCOUNT=01934f10-7c00-7000-8000-000000000031
readonly C20D_ACCOUNT=01934f10-7c00-7000-8000-00000000002e
readonly E03_CLIENT_ACCOUNT=01934f10-7c00-7000-8000-00000000002f
readonly C20B_ACCOUNT=01934f10-7c00-7000-8000-000000000030
readonly I17_ACCOUNT=01934f10-7c00-7000-8000-000000000038
readonly P22D_CLIENT_ACCOUNT=01934f10-7c00-7000-8000-000000000055
readonly I08_ACCOUNT=01934f10-7c00-7000-8000-00000000002d
readonly W02_ACCOUNT=01934f10-7c00-7000-8000-000000000032
readonly W03_ACCOUNT=01934f10-7c00-7000-8000-000000000033
readonly W13_ACCOUNT=01934f10-7c00-7000-8000-000000000034
readonly W23_ACCOUNT=01934f10-7c00-7000-8000-000000000035
readonly W15D_ACCOUNT=01934f10-7c00-7000-8000-000000000036
readonly W21_ACCOUNT=01934f10-7c00-7000-8000-000000000037
readonly E2EF5_CASTER_ACCOUNT=01934f10-7c00-7000-8000-000000000039
readonly C17D_ACCOUNT=01934f10-7c00-7000-8000-00000000003a
readonly C20A_ACCOUNT=01934f10-7c00-7000-8000-000000000040
readonly P10_ACCOUNT=01934f10-7c00-7000-8000-000000000044
readonly W09_ACCOUNT=01934f10-7c00-7000-8000-000000000045
readonly W15C_ACCOUNT=01934f10-7c00-7000-8000-000000000046
readonly C02_SORCERER_ACCOUNT=01934f10-7c00-7000-8000-000000000047
readonly C02_DRUID_ACCOUNT=01934f10-7c00-7000-8000-000000000048
readonly C08_ACCOUNT=01934f10-7c00-7000-8000-000000000049
readonly C10_ACCOUNT=01934f10-7c00-7000-8000-00000000004a
readonly C17B_ACCOUNT=01934f10-7c00-7000-8000-00000000004b
readonly P17_CASTER_ACCOUNT=01934f10-7c00-7000-8000-000000000050
readonly P06_ACCOUNT=01934f10-7c00-7000-8000-000000000051
readonly P01_ACCOUNT=01934f10-7c00-7000-8000-000000000052
readonly P22D_ACCOUNT=01934f10-7c00-7000-8000-000000000053
readonly G02_ACCOUNT=01934f10-7c00-7000-8000-000000000054
readonly S13_CASTER_ACCOUNT=01934f10-7c00-7000-8000-000000000070
readonly S13C_ACCOUNT=01934f10-7c00-7000-8000-000000000072
readonly M11A_ACCOUNT=01934f10-7c00-7000-8000-00000000009c
readonly M11A_CLIENT_ACCOUNT=01934f10-7c00-7000-8000-00000000009d
readonly M11B_ACCOUNT=01934f10-7c00-7000-8000-000000000073
readonly M11B_CLIENT_ACCOUNT=01934f10-7c00-7000-8000-000000000074
readonly I19_ACCOUNT=01934f10-7c00-7000-8000-000000000075
readonly S04C_ACCOUNT=01934f10-7c00-7000-8000-000000000076
readonly S04C_CLIENT_ACCOUNT=01934f10-7c00-7000-8000-000000000077
readonly C13_OWNER_ACCOUNT=01934f10-7c00-7000-8000-000000000060
readonly M01_WALKER_ACCOUNT=01934f10-7c00-7000-8000-000000000061
readonly M01_PEER_ACCOUNT=01934f10-7c00-7000-8000-000000000062
readonly C03_KNIGHT_ACCOUNT=01934f10-7c00-7000-8000-000000000078
readonly C03_SORCERER_ACCOUNT=01934f10-7c00-7000-8000-000000000079
readonly C03_CLIENT_ACCOUNT=01934f10-7c00-7000-8000-000000000063
readonly C20A_CLIENT_ACCOUNT=01934f10-7c00-7000-8000-000000000064
readonly E05_SELLER_ACCOUNT=01934f10-7c00-7000-8000-000000000065
readonly E05_BUYER_ACCOUNT=01934f10-7c00-7000-8000-000000000066
readonly E04_FIRST_ACCOUNT=01934f10-7c00-7000-8000-000000000067
readonly E04_SECOND_ACCOUNT=01934f10-7c00-7000-8000-000000000068
readonly P14_CLIENT_ACCOUNT=01934f10-7c00-7000-8000-000000000069
readonly C17A_CLIENT_ACCOUNT=01934f10-7c00-7000-8000-00000000006a
readonly C17B_CLIENT_ACCOUNT=01934f10-7c00-7000-8000-00000000006b
readonly C17D_CLIENT_ACCOUNT=01934f10-7c00-7000-8000-00000000006c
readonly S13_CLIENT_CASTER_ACCOUNT=01934f10-7c00-7000-8000-00000000006d
readonly S05_BIDDER_ACCOUNT=01934f10-7c00-7000-8000-00000000006e
readonly N04_REPORTER_ACCOUNT=01934f10-7c00-7000-8000-00000000006f
readonly P07_ACCOUNT=01934f10-7c00-7000-8000-000000000090
readonly P02_ACCOUNT=01934f10-7c00-7000-8000-000000000091
readonly P18_ACCOUNT=01934f10-7c00-7000-8000-000000000092
readonly C19B_SORCERER_ACCOUNT=01934f10-7c00-7000-8000-000000000093
readonly C19B_DRUID_ACCOUNT=01934f10-7c00-7000-8000-000000000094
readonly C19B_PALADIN_ACCOUNT=01934f10-7c00-7000-8000-000000000095
readonly C19B_KNIGHT_ACCOUNT=01934f10-7c00-7000-8000-000000000096
readonly C19B_MONK_ACCOUNT=01934f10-7c00-7000-8000-000000000097
readonly C07_ACCOUNT=01934f10-7c00-7000-8000-000000000098
readonly S16B_CLIENT_ACCOUNT=01934f10-7c00-7000-8000-000000000099
readonly S04B_FIRST_ACCOUNT=01934f10-7c00-7000-8000-00000000009a
readonly S04B_SECOND_ACCOUNT=01934f10-7c00-7000-8000-00000000009b
readonly S16A_ACCOUNT=01934f10-7c00-7000-8000-00000000009f
readonly S16B_ACCOUNT=01934f10-7c00-7000-8000-0000000000a0
readonly W22B_ACCOUNT=01934f10-7c00-7000-8000-0000000000a2
readonly SOULPIT_ACCOUNT=01934f10-7c00-7000-8000-0000000000a3
readonly M06_ACCOUNT=01934f10-7c00-7000-8000-0000000000a4
readonly W16_ACCOUNT=01934f10-7c00-7000-8000-0000000000a5
readonly FRESH_KEY_ID=node-boot-fresh-key-1
readonly RECOVERY_KEY_ID=node-boot-recovery-key-1
readonly WORLD_ID=01934f10-7c02-7001-805b-3b1122334401
readonly CHANNEL_ID=01934f10-7c03-7001-805b-3b1122334401
readonly INTENT_OPERATIONS=(01934f10-7c04-7001-805b-3b1122334401 01934f10-7c04-7002-805b-3b1122334402 01934f10-7c04-7003-805b-3b1122334403 01934f10-7c04-7004-805b-3b1122334404 01934f10-7c04-7007-805b-3b1122334407 01934f10-7c04-7008-805b-3b1122334408 01934f10-7c04-7009-805b-3b1122334409 01934f10-7c04-700a-805b-3b112233440a 01934f10-7c04-700b-805b-3b112233440b 01934f10-7c04-700c-805b-3b112233440c 01934f10-7c04-700d-805b-3b112233440d 01934f10-7c04-700e-805b-3b112233440e 01934f10-7c04-700f-805b-3b112233440f 01934f10-7c04-7020-805b-3b1122334420 01934f10-7c04-7021-805b-3b1122334421 01934f10-7c04-7023-805b-3b1122334423 01934f10-7c04-7024-805b-3b1122334424 01934f10-7c04-7025-805b-3b1122334425 01934f10-7c04-7026-805b-3b1122334426 01934f10-7c04-7027-805b-3b1122334427 01934f10-7c04-7028-805b-3b1122334428 01934f10-7c04-7029-805b-3b1122334429 01934f10-7c04-702a-805b-3b112233442a 01934f10-7c04-702b-805b-3b112233442b 01934f10-7c04-702c-805b-3b112233442c 01934f10-7c04-702e-805b-3b112233442e 01934f10-7c04-702f-805b-3b112233442f 01934f10-7c04-702d-805b-3b112233442d 01934f10-7c04-7030-805b-3b1122334430 01934f10-7c04-7031-805b-3b1122334431 01934f10-7c04-7032-805b-3b1122334432 01934f10-7c04-7033-805b-3b1122334433 01934f10-7c04-7034-805b-3b1122334434 01934f10-7c04-7035-805b-3b1122334435 01934f10-7c04-7036-805b-3b1122334436 01934f10-7c04-7037-805b-3b1122334437 01934f10-7c04-7038-805b-3b1122334438 01934f10-7c04-7039-805b-3b1122334439 01934f10-7c04-703a-805b-3b112233443a 01934f10-7c04-7040-805b-3b1122334440 01934f10-7c04-7044-805b-3b1122334444 01934f10-7c04-7045-805b-3b1122334445 01934f10-7c04-7046-805b-3b1122334446 01934f10-7c04-7047-805b-3b1122334447 01934f10-7c04-7048-805b-3b1122334448 01934f10-7c04-7049-805b-3b1122334449 01934f10-7c04-704a-805b-3b112233444a 01934f10-7c04-704b-805b-3b112233444b 01934f10-7c04-7050-805b-3b1122334450 01934f10-7c04-7051-805b-3b1122334451 01934f10-7c04-7052-805b-3b1122334452 01934f10-7c04-7053-805b-3b1122334453 01934f10-7c04-7054-805b-3b1122334454 01934f10-7c04-7070-805b-3b1122334470 01934f10-7c04-7072-805b-3b1122334472 01934f10-7c04-7073-805b-3b1122334473 01934f10-7c04-7074-805b-3b1122334474 01934f10-7c04-7075-805b-3b1122334475 01934f10-7c04-7076-805b-3b1122334476 01934f10-7c04-7077-805b-3b1122334477 01934f10-7c04-7055-805b-3b1122334455 01934f10-7c04-7060-805b-3b1122334460 01934f10-7c04-7061-805b-3b1122334461 01934f10-7c04-7062-805b-3b1122334462 01934f10-7c04-7063-805b-3b1122334463 01934f10-7c04-7064-805b-3b1122334464 01934f10-7c04-7065-805b-3b1122334465 01934f10-7c04-7066-805b-3b1122334466 01934f10-7c04-7067-805b-3b1122334467 01934f10-7c04-7068-805b-3b1122334468 01934f10-7c04-7069-805b-3b1122334469 01934f10-7c04-706a-805b-3b112233446a 01934f10-7c04-706b-805b-3b112233446b 01934f10-7c04-706c-805b-3b112233446c 01934f10-7c04-706d-805b-3b112233446d 01934f10-7c04-706e-805b-3b112233446e 01934f10-7c04-706f-805b-3b112233446f 01934f10-7c04-7090-805b-3b1122334490 01934f10-7c04-7091-805b-3b1122334491 01934f10-7c04-7092-805b-3b1122334492 01934f10-7c04-7093-805b-3b1122334493 01934f10-7c04-7094-805b-3b1122334494 01934f10-7c04-7095-805b-3b1122334495 01934f10-7c04-7096-805b-3b1122334496 01934f10-7c04-7097-805b-3b1122334497 01934f10-7c04-7098-805b-3b1122334498 01934f10-7c04-7099-805b-3b1122334499 01934f10-7c04-709a-805b-3b112233449a 01934f10-7c04-709b-805b-3b112233449b 01934f10-7c04-709c-805b-3b112233449c 01934f10-7c04-709d-805b-3b112233449d 01934f10-7c04-709e-805b-3b112233449e 01934f10-7c04-709f-805b-3b112233449f 01934f10-7c04-70a0-805b-3b11223344a0 01934f10-7c04-70a1-805b-3b11223344a1 01934f10-7c04-70a2-805b-3b11223344a2 01934f10-7c04-70a3-805b-3b11223344a3 01934f10-7c04-70a4-805b-3b11223344a4 01934f10-7c04-70a5-805b-3b11223344a5 01934f10-7c04-70a6-805b-3b11223344a6 01934f10-7c04-7022-805b-3b1122334422)
readonly SOULPIT_INSTANCE_ID=01934f10-7c05-7001-805b-3b1122334401
readonly SOULPIT_REPLACEMENT_INSTANCE_ID=01934f10-7c05-7002-805b-3b1122334401
# The v4 bootstrap intent explicitly binds name, sex and vocation.
readonly INTENT_NAMES=("Qualification One" "Qualification Two" "Packet One" "Packet Two" "Party One" "Party Two" "Party Three" "Party Four" "Sweep One" "Sweep Two" "Light Caster" "Primal Knight" "Rat Caster" "Returner Reward Player" "House Control Player" "Catalogue Player" "Monk Qualification Player" "Master Task Player" "Task Threshold Player" "Task Board Player" "Rune Caster" "Rune Target" "Augment Monk" "Locate Caster" "Locate Target" "Temple Respawn Player" "Coin Conversion Player" "Primal Bag Player" "Item Loss Player" "Spellbook Monk" "Hotkey Paladin" "Boosted Hunt Player" "Expiry Hunt Player" "Boosted Boss Player" "Scholar Monk" "Escort Knight" "Pickup Player" "Rune Scholar" "Challenge Knight" "Loss Sorcerer" "Resting Player" "Drome Sorcerer" "Fare Sorcerer" "Ranged Sorcerer" "Rod Druid" "Poison Knight" "Soul Sorcerer" "Unseen Sorcerer" "Exiva Row Caster" "Wheel Row Sorcerer" "Charm Row Sorcerer" "Tracker Row Sorcerer" "Wheel Build Player" "Party Caster" "Condition Caster" "Rope Caster" "Rope Client" "Gem Knight" "Chat Speaker" "Chat Client" "Tracker Sorcerer" "Summoner Player" "Walking Player" "Walking Peer" "Armour Player" "Capacity Player" "Market Seller" "Market Buyer" "Trade First" "Trade Second" "Statue Player" "Haste Player" "Invisible Player" "Challenging Knight" "Party Spell Player" "Hall Bidder" "Report Writer" "Atelier Row Sorcerer" "Bosstiary Row Knight" "Forge Row Player" "Kit Row Sorcerer" "Kit Row Druid" "Kit Row Paladin" "Kit Row Knight" "Kit Row Monk" "Field Row Sorcerer" "Stats Row Knight" "Chat Row Alpha" "Chat Row Bravo" "Ledge Caster" "Ledge Client" "Taint Client" "Seeded Axe Knight" "Seeded Wand Sorcerer" "Vocation Row Knight" "Training Row Knight" "Loot Row Knight" "Soulpit Row Knight" "Door Row Knight" "Summer Row Knight" "Boss Chain Knight")
# Runtime build writers bind to the shipped training formula's content revision,
# just as the S3-B seam does; progression is initialized from this interpretation.
# The served readiness.content_revision is this same revision: the quest and Task Board
# owners refuse a Character whose stored progression content differs from the served one.
readonly INTERPRETATION=(nb-profile-1 nb-ruleset-1 s3b-content-1 newhaven-starter-r1)
# The second, Open PvP (world_type=2) World of the World pass: its own Accounts, intents and node.
readonly PVP_WORLD_ID=01934f10-7c02-7002-805b-3b1122334402
readonly PVP_CHANNEL_ID=01934f10-7c03-7002-805b-3b1122334402
# The two arena players, then the prepared fixtures: Adventurer victim, killer, one victim
# each for the blessing consumption and blessing service rows, the rune caster and three more
# killers. A kill locks its killer in the World for 15 minutes, so no fight reuses one.
readonly PVP_ACCOUNT_IDS=(01934f10-7c00-7000-8000-000000000005 01934f10-7c00-7000-8000-000000000006 01934f10-7c00-7000-8000-00000000003b 01934f10-7c00-7000-8000-00000000003c 01934f10-7c00-7000-8000-00000000003d 01934f10-7c00-7000-8000-00000000003e 01934f10-7c00-7000-8000-00000000003f 01934f10-7c00-7000-8000-000000000041 01934f10-7c00-7000-8000-000000000042 01934f10-7c00-7000-8000-000000000043)
readonly PVP_INTENT_OPERATIONS=(01934f10-7c04-7005-805b-3b1122334405 01934f10-7c04-7006-805b-3b1122334406 01934f10-7c04-703b-805b-3b112233443b 01934f10-7c04-703c-805b-3b112233443c 01934f10-7c04-703d-805b-3b112233443d 01934f10-7c04-703e-805b-3b112233443e 01934f10-7c04-703f-805b-3b112233443f 01934f10-7c04-7041-805b-3b1122334441 01934f10-7c04-7042-805b-3b1122334442 01934f10-7c04-7043-805b-3b1122334443)
readonly PVP_INTENT_NAMES=("Arena One" "Arena Two" "Arena Adventurer" "Arena Killer" "Arena Pilgrim" "Arena Penitent" "Arena Runecaster" "Arena Hunter" "Arena Avenger" "Arena Warden")
readonly PVP_VOCATIONS=(Knight Sorcerer Sorcerer Knight Sorcerer Sorcerer Sorcerer Knight Knight Knight)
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
node_boot_row_selection() { # batch|w11|w19a|a01|a30|a38|christmas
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
        w19a = ((12, "W19a.full"), (216, "W19a.client"))
        rows = ((14, "W23.full"),) if mode == "w23" else ((319, "A01.full"),) if mode == "a01" else ((336, "A30.full"),) if mode == "a30" else ((344, "A38.full"),) if mode == "a38" else ((22, "W11.full"),) if mode == "w11" else w19a
        if mode == "christmas":
            # These rows also need the active seasonal event; only W19a owes a fixed verdict.
            rows = w19a + ((265, "G33.full"), (332, "W05d.client"))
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
  # The published world, whose digest admits the rows bound to the whole bundle.
  full) WORLD_REGIONS=full ;;
  *) blocked invalid_world_profile ;;
esac
# Extend only the indexed W11 run with its published contacts and boss cells.
w11_rows=""
if [[ "$NODE_BOOT_WORLD" == 1 && "$NODE_BOOT_SPELLS" == 0 ]]; then
  w11_rows="$(node_boot_row_selection w11)"
  if [[ "$NODE_BOOT_WORLD_PROFILE" == town && -n "$(node_boot_row_selection w23)" ]]; then
    WORLD_REGIONS+=';125,121'
  fi
  # Iriana of the Top of the City quest.
  if [[ "$NODE_BOOT_WORLD_PROFILE" == town && -n "$(node_boot_row_selection a01)" ]]; then
    WORLD_REGIONS+=';128,122'
  fi
fi
# A38 alone plays from the first entry, so its node starts new characters on the Newhaven islet
# and its world reaches the village, Rookgaard and the way between them.
ENTRY_X=32369 ENTRY_Y=32238
if [[ "$NODE_BOOT_WORLD" == 1 && "$NODE_BOOT_SPELLS" == 0 && "${OTERYN_E2E_ROW_BATCH-}" == 344:1 \
  && -n "$(node_boot_row_selection a38)" ]]; then
  ENTRY_X=32534 ENTRY_Y=32513
  [[ "$NODE_BOOT_WORLD_PROFILE" == full ]] || WORLD_REGIONS+=';127,126;125,125;126,127'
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
# The Open PvP World is a second full node on the same runner. Start it only for a
# selection with a row that connects to it: the mp, f5, f6, f7cont and p16 groups,
# S02.full, P12c.full, C20c.client, S08.client, A34.full or A35.full.
node_boot_needs_pvp_world() {
  local group row
  [[ -n "$node_boot_groups" ]] || return 0
  for group in ${node_boot_groups//,/ }; do
    case "$group" in
      c19a|core|corerows|creature_sweep|f4|f7add|f7clock|f7forge|f7run|interaction_sweep|item_sweep|npc_sweep|quest_sweep) ;;
      rows)
        for row in S02.full P12c.full C20c.client S08.client A34.full A35.full; do
          [[ "$(NODE_BOOT_E2E_ONLY="$node_boot_groups" python3 \
            "$GAME_SOURCE/tools/qualification/node_boot/row_selection.py" "$row")" == 0 ]] || return 0
        done ;;
      *) return 0 ;;
    esac
  done
  return 1
}
pvp_world=1
node_boot_needs_pvp_world || pvp_world=0
# The blessing service row visits every pilgrimage NPC. Humphrey, Kais, Kawill and Nomad
# stand outside the town regions.
if [[ "$NODE_BOOT_WORLD_PROFILE" == town && ( -z "$node_boot_groups" \
  || ",$node_boot_groups," == *,f6,* || ",$node_boot_groups," == *,p16,* ) ]]; then
  WORLD_REGIONS+=';126,123;128,127;127,124;124,122'
fi
# The NPC sweep uses authored placement cells in addition to the normal profile.
# Retain the town entry and existing qualification facts in the same bundle.
if [[ "$NODE_BOOT_WORLD_PROFILE" != full && "$NODE_BOOT_WORLD" == 1 && ",${node_boot_groups}," == *,npc_sweep,* ]]; then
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
readonly NODE_BOOT_WORLD_PROFILE WORLD_REGIONS w11_rows ENTRY_X ENTRY_Y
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
  BOOTSTRAP_ACCOUNTS+=("$PACKET_ACCOUNT_ID" "$SECOND_PACKET_ACCOUNT_ID" "${EXTRA_WORLD_ACCOUNTS[@]}" "$LIGHT_ACCOUNT_ID" "$W10_ACCOUNT_ID" "$C16C_ACCOUNT_ID" "$G17_ACCOUNT" "$G01_ACCOUNT" "$G23_ACCOUNT" "$C11_ACCOUNT_ID" "$P04_ACCOUNT_ID" "$P04_399_ACCOUNT_ID" "$P04_400_ACCOUNT_ID" "$C06_CASTER_ACCOUNT" "$C06_PEER_ACCOUNT" "$C12_MONK_ACCOUNT" "$C05_EXIVA_ACCOUNT" "$C05_TARGET_ACCOUNT" "$C20D_ACCOUNT" "$E03_CLIENT_ACCOUNT" "$I08_ACCOUNT" "$C20B_ACCOUNT" "$G13_MONK_ACCOUNT" "$I17_ACCOUNT" "$W02_ACCOUNT" "$W03_ACCOUNT" "$W13_ACCOUNT" "$W15D_ACCOUNT" "$W21_ACCOUNT" "$W23_ACCOUNT" "$E2EF5_CASTER_ACCOUNT" "$C17D_ACCOUNT" "$C20A_ACCOUNT" "$P10_ACCOUNT" "$W09_ACCOUNT" "$W15C_ACCOUNT" "$C02_SORCERER_ACCOUNT" "$C02_DRUID_ACCOUNT" "$C08_ACCOUNT" "$C10_ACCOUNT" "$C17B_ACCOUNT" "$P17_CASTER_ACCOUNT" "$P06_ACCOUNT" "$P01_ACCOUNT" "$P22D_ACCOUNT" "$SOULPIT_ACCOUNT" "$M06_ACCOUNT" "$G02_ACCOUNT" "$S13_CASTER_ACCOUNT" "$S13C_ACCOUNT" "$M11B_ACCOUNT" "$M11B_CLIENT_ACCOUNT" "$I19_ACCOUNT" "$S04C_ACCOUNT" "$S04C_CLIENT_ACCOUNT" "$P22D_CLIENT_ACCOUNT" "$C13_OWNER_ACCOUNT" "$M01_WALKER_ACCOUNT" "$M01_PEER_ACCOUNT" "$C03_CLIENT_ACCOUNT" "$C20A_CLIENT_ACCOUNT" "$E05_SELLER_ACCOUNT" "$E05_BUYER_ACCOUNT" "$E04_FIRST_ACCOUNT" "$E04_SECOND_ACCOUNT" "$P14_CLIENT_ACCOUNT" "$C17A_CLIENT_ACCOUNT" "$C17B_CLIENT_ACCOUNT" "$C17D_CLIENT_ACCOUNT" "$S13_CLIENT_CASTER_ACCOUNT" "$S05_BIDDER_ACCOUNT" "$N04_REPORTER_ACCOUNT" "$P07_ACCOUNT" "$P02_ACCOUNT" "$P18_ACCOUNT" "$C19B_SORCERER_ACCOUNT" "$C19B_DRUID_ACCOUNT" "$C19B_PALADIN_ACCOUNT" "$C19B_KNIGHT_ACCOUNT" "$C19B_MONK_ACCOUNT" "$C07_ACCOUNT" "$S16B_CLIENT_ACCOUNT" "$S04B_FIRST_ACCOUNT" "$S04B_SECOND_ACCOUNT" "$M11A_ACCOUNT" "$M11A_CLIENT_ACCOUNT" "$W11_CLIENT_ACCOUNT" "$W16_ACCOUNT")
  BOOTSTRAP_ACCOUNTS+=("$C03_KNIGHT_ACCOUNT" "$C03_SORCERER_ACCOUNT" "$S16A_ACCOUNT" "$S16B_ACCOUNT" "$W22B_ACCOUNT")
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
source "$GAME_SOURCE/tools/qualification/node_boot/provision_stack.sh"
source "$GAME_SOURCE/tools/qualification/node_boot/stage_diagnostics.sh"
source "$GAME_SOURCE/tools/qualification/node_boot/stage_scenarios.sh"

if [[ "${NODE_BOOT_LIFECYCLE:-}" == game_platform ]]; then
  game_platform_identity
  exit "$?"
fi

seam_stage_name=seam_stages
[[ "$NODE_BOOT_SPELLS" != 1 ]] || seam_stage_name=spell_scenarios
if [[ "$NODE_BOOT_REUSE_STACK" == 1 ]]; then
  reused_christmas="$(christmas_rows)"
  if [[ -n "$reused_christmas" && "${kept_seasonal_fixture:-}" != christmas_epoch_1 ]]; then
    result='BLOCKED reason=kept_stack_requires_christmas_epoch_1'
    exit 2
  fi
  stage "$seam_stage_name" -- seam_stages
else
stage operator_setup -- operator_setup
stage configuration_negatives operator_setup -- configuration_negatives
assignment_needs=operator_setup
if [[ "$NODE_BOOT_D150_LEGACY" == 1 ]]; then
  stage legacy_d150_seed operator_setup -- legacy_d150_seed
  assignment_needs=legacy_d150_seed
fi
stage node_assigned_ready "$assignment_needs" -- node_assigned_ready
stage control_socket_peer node_assigned_ready -- control_socket_peer
if [[ "$NODE_BOOT_D150_LEGACY" == 1 ]]; then
  stage legacy_d150_register_starter node_assigned_ready -- legacy_d150_register_starter
  stage "$seam_stage_name" legacy_d150_register_starter -- seam_stages
else
  stage character_bootstrap node_assigned_ready -- character_bootstrap
  if [[ "$NODE_BOOT_WORLD" == 1 && "$pvp_world" == 1 ]]; then
    # MP01's PvP rows report this World's absence themselves, so the seam stage does not need it.
    stage pvp_world_ready node_assigned_ready -- pvp_world_ready
    stage pvp_character_bootstrap pvp_world_ready -- pvp_character_bootstrap
  fi
  stage "$seam_stage_name" character_bootstrap -- seam_stages
fi
fi
if [[ "$NODE_BOOT_KEEP_STACK$NODE_BOOT_REUSE_STACK" == 00 ]]; then
if [[ "$NODE_BOOT_WORLD" == 1 && "$NODE_BOOT_D150_LEGACY" == 0 && "$pvp_world" == 1 ]]; then
  stage pvp_world_shutdown pvp_world_ready -- pvp_world_shutdown
fi
stage graceful_shutdown node_assigned_ready -- graceful_shutdown
stage restart_without_supersession graceful_shutdown -- restart_without_supersession
stage superseding_replacement graceful_shutdown -- superseding_replacement
stage signal_before_ready superseding_replacement -- signal_before_ready
NODE_PID=""
elif [[ ${STATUS[node_assigned_ready]:-PASS} == PASS ]]; then
  # The shutdown and restart stages did not run, so this is never a qualification pass.
  if [[ "$NODE_BOOT_REUSE_STACK" == 0 ]]; then
    # The assignment stage records the node PID and any verified seasonal fixture.
    # shellcheck source=/dev/null
    NODE_PID="$(source "$VARS"; printf '%s' "${NODE_PID:-}")"
    PVP_GAME_PORT="$(source "$VARS"; printf '%s' "$PVP_GAME_PORT")"
    node_seasonal_fixture="$(source "$VARS"; printf '%s' "${node_seasonal_fixture:-}")"
    [[ -z "$NODE_PID" ]] || save_reuse_state
  fi
  ORDER+=(stack_kept)
  STATUS[stack_kept]="SKIP(shutdown and restart stages not run)"
fi

# The failed rows of this pass, grouped by their first cause, ahead of the stage table.
python3 "$GAME_SOURCE/tools/qualification/node_boot/failure_summary.py" "$WORK"/stage-*.log \
  ${GITHUB_STEP_SUMMARY:+--summary "$GITHUB_STEP_SUMMARY"} || true
echo "NODE_BOOT_STAGES"
failures=0
for name in "${ORDER[@]}"; do
  printf 'NODE_BOOT_STAGE %-30s %s\n' "$name" "${STATUS[$name]}"
  [[ ${STATUS[$name]} == PASS ]] || failures=$((failures + 1))
done
unset FRESH_SEED_HEX RECOVERY_SEED_HEX
if [[ $failures == 0 ]]; then
  if [[ "$NODE_BOOT_D150_LEGACY" == 1 ]]; then
    result=NODE_BOOT_D150_PASS
  else
    result=NODE_BOOT_PASS
  fi
elif [[ $failures == 1 && ${STATUS[stack_kept]:-} == SKIP* ]]; then
  # Every stage that ran passed and the stack stays up; still not a qualification pass.
  result=NODE_BOOT_PARTIAL
  exit 3
else
  exit 1
fi
