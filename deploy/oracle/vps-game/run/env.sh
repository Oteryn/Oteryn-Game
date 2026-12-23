set -euo pipefail; set +x
export LC_ALL=C KIT=$HOME/vps-game
export GAME_SHA=e6ec9e196489c0cddf2a92d1cdd3c8f91034d5f2
export GAME_IMAGE=oteryn-game:$GAME_SHA-amd64
WORLD=01a2a271-e280-750b-b5ab-8e2544e287b3
CHANNEL=01a2a271-e28a-7d98-8fba-602bdd9fb205
IN=/srv/oteryn/game; INOPS=/srv/oteryn/game-ops
RUNTIME=/opt/oteryn-oracle/game-runtime.compose.yml
CONTROLLER=/opt/oteryn-oracle/state/game-controller
REPORT=(--report-config $INOPS/report.toml --node-config $IN/node/node.toml)
rt()  { sudo docker compose -f $RUNTIME "$@"; }
ops() { rt run --rm -T --no-deps ops "$@"; }
sql() { sudo docker exec -i -u postgres oteryn-oracle-game-postgres-1 psql -Xq -v ON_ERROR_STOP=1 -d oteryn_game "$@"; }
# PLATFORM = reviewed Platform checkout at the deployed SHA
: "${PLATFORM:?set PLATFORM}"; cd "$PLATFORM"
step() { printf '\n== %s\n' "$1"; }
