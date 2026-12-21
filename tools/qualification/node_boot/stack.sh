# Sourced by run.sh.
if [[ "$NODE_BOOT_REUSE_STACK" == 0 ]]; then
make_ca() {
  openssl req -x509 -newkey rsa:2048 -sha256 -nodes -days 1 \
    -subj "/CN=$2" -keyout "$WP5_PKI/$1.key" -out "$WP5_PKI/$1.crt" >/dev/null 2>&1
}
make_leaf() {
  local prefix=$1 subject=$2 ca=$3 usage=$4 san=${5:-}
  openssl req -new -newkey rsa:2048 -nodes -sha256 -subj "/CN=$subject" \
    -keyout "$WP5_PKI/$prefix.key" -out "$WP5_PKI/$prefix.csr" >/dev/null 2>&1
  printf 'basicConstraints=CA:FALSE\nkeyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=%s\n' "$usage" > "$WP5_PKI/$prefix.ext"
  [[ -z "$san" ]] || printf 'subjectAltName=%s\n' "$san" >> "$WP5_PKI/$prefix.ext"
  openssl x509 -req -sha256 -days 1 -in "$WP5_PKI/$prefix.csr" -CA "$WP5_PKI/$ca.crt" \
    -CAkey "$WP5_PKI/$ca.key" -CAcreateserial -extfile "$WP5_PKI/$prefix.ext" \
    -out "$WP5_PKI/$prefix.crt" >/dev/null 2>&1
}
make_ca server-ca node-boot-server-ca
make_ca client-ca node-boot-client-ca
make_ca db-ca node-boot-db-ca
make_leaf server source.test server-ca serverAuth DNS:source.test
make_leaf client oteryn-game-native-evidence client-ca clientAuth
make_leaf db db.node-boot.test db-ca serverAuth DNS:db.node-boot.test
# The nginx topology expects the S3-B intent client files; the node uses the
# single evidence identity for both routes.
cp "$WP5_PKI/client.crt" "$WP5_PKI/intent-client.crt"
cp "$WP5_PKI/client.key" "$WP5_PKI/intent-client.key"
# An end-entity certificate: TLS rejects a CA certificate used as a server leaf.
# NODE_BOOT_PUBLIC_HOST (default 127.0.0.1): the host the Platform route advertises to clients;
# a non-loopback value is added to the gameplay certificate SAN next to localhost.
public_san=""
case "${NODE_BOOT_PUBLIC_HOST:-127.0.0.1}" in
  127.0.0.1|localhost) ;;
  *[!0-9.]*) public_san=",DNS:$NODE_BOOT_PUBLIC_HOST" ;;
  *) public_san=",IP:$NODE_BOOT_PUBLIC_HOST" ;;
esac
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 1 \
  -subj "/CN=localhost" -addext "subjectAltName=DNS:localhost$public_san" \
  -addext "basicConstraints=critical,CA:FALSE" -addext "keyUsage=critical,digitalSignature" \
  -addext "extendedKeyUsage=serverAuth" \
  -keyout "$WP5_PKI/gameplay.key" -out "$WP5_PKI/gameplay.crt" >/dev/null 2>&1
openssl genpkey -algorithm ed25519 -out "$WP5_PKI/fresh-signing.pem" >/dev/null 2>&1
raw_hex() { tail -c 32 | od -An -v -tx1 | tr -d ' \n'; }
FRESH_PUBLIC_HEX="$(openssl pkey -in "$WP5_PKI/fresh-signing.pem" -pubout -outform DER | raw_hex)"
FRESH_SEED_HEX="$(openssl pkey -in "$WP5_PKI/fresh-signing.pem" -outform DER | raw_hex)"
# Separate ephemeral Recovery key (#822 resume); fixed issuer/profile/purpose is not Fresh.
openssl genpkey -algorithm ed25519 -out "$WP5_PKI/recovery-signing.pem" >/dev/null 2>&1
RECOVERY_PUBLIC_HEX="$(openssl pkey -in "$WP5_PKI/recovery-signing.pem" -pubout -outform DER | raw_hex)"
RECOVERY_SEED_HEX="$(openssl pkey -in "$WP5_PKI/recovery-signing.pem" -outform DER | raw_hex)"
[[ ${#RECOVERY_PUBLIC_HEX} == 64 && ${#RECOVERY_SEED_HEX} == 64 ]]
evidence "pins platform=$NODE_BOOT_PLATFORM_PIN topology=$NODE_BOOT_TOPOLOGY game=$(git rev-parse HEAD)"

# TLS-verified PostgreSQL 18.6 for the Game durability root. It always logs lock waits
# (after 200 ms), deadlocks and statements of 500 ms or more without parameter values,
# and loads pg_stat_statements, so every run carries its own database evidence.
if [[ "$NODE_BOOT_UNPRIVILEGED" != 1 ]]; then
  chmod 644 "$WP5_PKI/db.crt" "$WP5_PKI/db.key"
fi
docker run --detach --name "$PG_CONTAINER" --publish "127.0.0.1:$PG_PORT:5432" \
  --env POSTGRES_USER=oteryn_node_boot_admin --env POSTGRES_PASSWORD="$PG_ADMIN_PASSWORD" \
  --env POSTGRES_DB=postgres --volume "$WP5_PKI/db.crt:/tls/db.crt:ro" \
  --volume "$WP5_PKI/db.key:/tls/db.key:ro" --entrypoint bash "$PG_IMAGE" -c \
  'install -o postgres -m 0600 /tls/db.key /tmp/db.key && install -o postgres -m 0644 /tls/db.crt /tmp/db.crt && exec docker-entrypoint.sh postgres -c ssl=on -c ssl_cert_file=/tmp/db.crt -c ssl_key_file=/tmp/db.key -c log_lock_waits=on -c deadlock_timeout=200ms -c log_min_duration_statement=500 -c log_parameter_max_length=0 -c log_parameter_max_length_on_error=0 -c shared_preload_libraries=pg_stat_statements -c "log_line_prefix=%m [%p] %u "' >/dev/null
chmod 600 "$WP5_PKI/db.key"
# Probe over TCP: the entrypoint's temporary init server listens on the unix socket only
# and is shut down after init, so a socket probe can pass before the real server is up.
pg_ready=0
for _ in $(seq 1 60); do
  docker exec "$PG_CONTAINER" pg_isready -h 127.0.0.1 -p 5432 -U oteryn_node_boot_admin -d postgres >/dev/null 2>&1 && { pg_ready=1; break; }
  sleep 1
done
[[ $pg_ready == 1 ]] || fail "postgres_ready"
echo "CREATE DATABASE oteryn_node_boot" | psql_admin postgres
# Keep the statistics view in the maintenance database.
echo "CREATE EXTENSION pg_stat_statements" | psql_admin postgres
[[ "$(echo 'SHOW server_version_num' | psql_admin oteryn_node_boot)" == 180006 ]] || fail "postgres_version"
[[ "$(echo 'SHOW ssl' | psql_admin oteryn_node_boot)" == on ]] || fail "postgres_tls"
ADMIN_URL="postgresql://oteryn_node_boot_admin:$PG_ADMIN_PASSWORD@127.0.0.1:$PG_PORT/oteryn_node_boot"

capture_s16a() {
  [[ "$NODE_BOOT_WORLD" == 1 && "$NODE_BOOT_D150_LEGACY" == 0 ]] || return 0
  local selected capture_dir="${E2E_ALL_CAPTURE_DIR:-}"
  selected="$(python3 "$GAME_SOURCE/tools/qualification/node_boot/row_selection.py" S16a.client)" || return 1
  [[ "$selected" == 1 ]] || return 0
  if [[ -z "$capture_dir" ]]; then
    capture_dir="$(mktemp -d "$WORK/s16a-captures.XXXXXX")" || return 1
  fi
  if ! E2E_ALL_CAPTURE_DIR="$capture_dir" OTERYN_TEST_POSTGRES_ADMIN_URL="$ADMIN_URL" \
    bash "$GAME_SOURCE/tools/qualification/node_boot/s16a_capture.sh"; then
    printf '%s\n' 'SEAM_EVIDENCE e2e_all scenario=S16a.client status=FAIL seconds=0 cause=assertion root=S16a.client/capture-or-replay'
    return 1
  fi
  # The seam stage replays from its own capture directory; it copies this file in.
  S16A_CAPTURE_FILE="$capture_dir/s16a-wire.bin"
}
capture_s16a

# Use the merged native producer for every shard; the PHP producer is retired.
if [[ "$NODE_BOOT_UNPRIVILEGED" == 1 ]]; then
  npm_config_cache="${npm_config_cache:-$WORK/npm-cache}" game_platform_start
else
  game_platform_start
fi
if [[ "$NODE_BOOT_WORLD" == 1 && "$NODE_BOOT_LIFECYCLE" == native_reference && "$NODE_BOOT_D150_LEGACY" == 0 ]]; then
  seed_mp_accounts
  # I07.full uses the second core account. P19 and W15c use the packet pair.
  # Seed these disposable accounts at the Platform snapshot authority before admission.
  platform_db="$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["database"])' "$WORK/portal-report.json")"
  [[ "$platform_db" =~ ^portal_e2e_[0-9a-f]{12}$ ]] || fail "invalid Premium fixture database"
  sweep_premium="$SECOND_ACCOUNT_ID"
  if [[ ",${node_boot_groups}," == *,npc_sweep,* ]]; then
    sweep_premium="${EXTRA_WORLD_ACCOUNTS[4]}"
  fi
  docker exec -i "$GP_PG_CONTAINER" psql -Xq -v ON_ERROR_STOP=1 \
    -U game_platform_admin -d "$platform_db" \
    -v core_second="$SECOND_ACCOUNT_ID" -v packet_first="$PACKET_ACCOUNT_ID" \
    -v packet_second="$SECOND_PACKET_ACCOUNT_ID" -v sweep_premium="$sweep_premium" -v c12_monk="$C12_MONK_ACCOUNT" <<'SQL_PREMIUM_FIXTURE'
WITH accounts AS (
    INSERT INTO premium_authority (account_id)
    SELECT DISTINCT account_id FROM (VALUES
        (:'core_second'::uuid), (:'packet_first'::uuid), (:'packet_second'::uuid), (:'sweep_premium'::uuid), (:'c12_monk'::uuid)
    ) AS selected(account_id)
    RETURNING account_id
), grants AS (
    INSERT INTO premium_ledger (
        request_id, account_id, actor_id, event_type, duration_days, reason_sha256,
        entitlement_id, lifecycle_revision, delta_seconds, effective_from, effective_until
    )
    SELECT uuidv7(), account_id, account_id, 'GRANT', 1,
           sha256(convert_to('Disposable node-boot Premium fixture', 'UTF8')),
           uuidv7(), 1, 86400, date_trunc('second', statement_timestamp()),
           date_trunc('second', statement_timestamp()) + interval '86400 seconds'
    FROM accounts
    RETURNING request_id, account_id, actor_id
)
INSERT INTO premium_audit (request_id, account_id, actor_id, event_name)
SELECT request_id, account_id, actor_id, 'products.premium_granted' FROM grants;
SQL_PREMIUM_FIXTURE
fi

# Shipped binaries and the SEAM client harness.
if [[ -z "$NODE_BOOT_LIBTEST" ]]; then
  cargo +1.100.1 build --locked -p oteryn-game-server --bins "${NODE_CLOCK_FEATURES[@]}" "${NODE_SPAWN_FEATURES[@]}"
  cargo +1.100.1 test --locked -p oteryn-game-server --lib --no-run "${NODE_CLOCK_FEATURES[@]}" "${NODE_SPAWN_FEATURES[@]}"
fi

# Deployment administration: service user, directories, roles, migration.
if [[ "$NODE_BOOT_UNPRIVILEGED" == 1 ]]; then
  SERVICE_UID="$(id -u)"
else
  sudo useradd --system --no-create-home --shell /usr/sbin/nologin "$SERVICE_USER" 2>/dev/null || true
  SERVICE_UID="$(id -u "$SERVICE_USER")"
fi
install_owned root:root -d -m 0755 "$BASE" "$BASE/bin" "$BASE/state" "$BASE/fence-parent" "$BASE/node"
install_owned root:root -d -m 0700 "$BASE/ops"
if [[ "$NODE_BOOT_SPELLS" == 1 || "$NODE_BOOT_WORLD" == 1 ]]; then
  # Stage only declared, hash-bound inputs; never publish unrelated siblings.
  python3 - "$NODE_BOOT_SPELL_MANIFEST" "$GAME_SOURCE" "$WORK/gameplay" <<'PY_STAGE'
import hashlib
import json
import pathlib
import sys

manifest = pathlib.Path(sys.argv[1]).resolve(strict=True)
repo_root = pathlib.Path(sys.argv[2]).resolve(strict=True)
staged = pathlib.Path(sys.argv[3])
fields = {
    "catalog", "source_selection", "creature_profiles", "presentation_profiles",
    "item_profiles", "spell_appearances", "build_training", "familiar_config",
    "familiar_defenses", "wheel_profile", "source_world", "progression", "item_keys",
    "loot_tables",
    "cosmetics", "starting_loadout_item_profiles", "item_profile_updates",
}
manifest_bytes = manifest.read_bytes()
document = json.loads(manifest_bytes)
# Staged paths are repository-relative, so a locator that leaves the manifest directory
# (the canonical manifest's source_world and wheel_profile) lands where it resolves.
selected = {manifest.relative_to(repo_root).as_posix(): manifest_bytes}
for field in fields:
    pin = document.get(field)
    if pin is None:
        continue
    raw = pin["path"]
    locator = pathlib.PurePosixPath(raw)
    if locator.is_absolute() or "\\" in raw:
        raise ValueError("unsafe manifest locator")
    source = manifest.parent.joinpath(*locator.parts).resolve(strict=True)
    if not source.is_relative_to(repo_root):
        raise ValueError("manifest input escapes repository root")
    data = source.read_bytes()
    if hashlib.sha256(data).hexdigest() != pin["sha256"]:
        raise ValueError("manifest input digest mismatch")
    name = source.relative_to(repo_root).as_posix()
    if name in selected and selected[name] != data:
        raise ValueError("conflicting manifest input")
    selected[name] = data
sys.path.insert(0, str(repo_root / "tools/qualification/spells"))
from provisioning_inputs import select_cosmetics_inputs
select_cosmetics_inputs(document, manifest, repo_root, selected)
staged.mkdir(mode=0o700)
for name, data in selected.items():
    destination = staged / name
    destination.parent.mkdir(parents=True, exist_ok=True)
    destination.write_bytes(data)
PY_STAGE
  install_owned root:root -d -m 0755 "$BASE/gameplay"
  "${as_operator[@]}" cp -R "$WORK/gameplay/." "$BASE/gameplay/"
  "${as_operator[@]}" chmod -R a+rX "$BASE/gameplay"
  evidence "spell_input=full_manifest manifest_sha256=$(sha256sum "$NODE_BOOT_SPELL_MANIFEST" | cut -d ' ' -f 1) activation_wait_seconds=$NODE_ACTIVATION_WAIT_SECONDS"
fi
MAP_REVISION=map-s3b-1
if [[ "$NODE_BOOT_WORLD" == 1 ]]; then
  evidence "world_profile=$NODE_BOOT_WORLD_PROFILE regions=$WORLD_REGIONS"
  compile_world=compile-regions
  if [[ "$NODE_BOOT_WORLD_PROFILE" == town ]]; then compile_world=compile-town-qualification; fi
  "${WORLD_COMPILER[@]}" "$compile_world" "$GAME_SOURCE" "$GAME_SOURCE/content/world/pins/oteryn.identity.json" "$WORK/world.otwb" "$WORLD_REGIONS" > "$WORK/world-compile.json"
  PIN="$WORK/world.json"
  python3 - "$GAME_SOURCE/content/world/pins/oteryn.json" "$WORK/world-compile.json" "$PIN" <<'PY_REGION_PIN'
import json, sys
pin = json.load(open(sys.argv[1]))
pin["schema"] = "OTERYN_QUALIFICATION_WORLD/v1"
pin["digest"] = json.load(open(sys.argv[2]))["digest"]
pin["entry_start"] = {"x": 32369, "y": 32238, "floor": -7}
with open(sys.argv[3], "w") as output:
    json.dump(pin, output, sort_keys=True)
PY_REGION_PIN
  WORLD_DIGEST="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["digest"])' "$PIN")"
  install_owned root:root -d -m 0755 "$BASE/world"
  install_owned root:root -m 0644 "$WORK/world.otwb" "$BASE/world/world.otbundle"
  install_owned root:root -m 0644 "$PIN" "$BASE/world/world.json"
  python3 "$GAME_SOURCE/deploy/synology-game/stage_npc_data.py" \
    "$GAME_SOURCE/deploy/synology-game/npc-data.pin.json" "$GAME_SOURCE" "$WORK/npc-data"
  "${as_operator[@]}" cp -R "$WORK/npc-data" "$BASE/npc-data"
  "${as_operator[@]}" chmod -R a+rX "$BASE/npc-data"
  NODE_NPC_ARGS=(--npc-data-project "$BASE/npc-data/content/world"
    --npc-data-sha256 "$(<"$WORK/npc-data/PROJECT_SHA256")")
  MAP_REVISION="$WORLD_DIGEST"
fi
install_owned "$SERVICE_UID" -d -m 0700 "$BASE/fence-parent/fence" "$BASE/run"
install_owned "$SERVICE_UID" -d -m 0755 "$BASE/node/secrets"
install_owned root -m 0755 "$TARGET/oteryn-game-server" "$TARGET/oteryn-game-ops" "$TARGET/oteryn-game-migrate" "$BASE/bin/"
OTERYN_GAME_MIGRATION_DATABASE_URL="$ADMIN_URL" "$BASE/bin/oteryn-game-migrate"
if [[ "$NODE_BOOT_WORLD" == 1 ]]; then
  psql_admin oteryn_node_boot < "$GAME_SOURCE/tools/qualification/node_boot/market_clock.sql"
fi
psql_admin oteryn_node_boot <<SQL
CREATE ROLE nb_control LOGIN PASSWORD '$CONTROL_PASSWORD' IN ROLE oteryn_game_control;
CREATE ROLE nb_runtime LOGIN PASSWORD '$RUNTIME_PASSWORD' IN ROLE oteryn_game_runtime;
GRANT CONNECT ON DATABASE oteryn_node_boot TO nb_control, nb_runtime;
SQL
secret_to() { # owner source destination
  install_owned "$1" -m 0600 "$2" "$3"
}
stage_chat_relay_keys() { # node secrets directory
  { printf '1 0 '; openssl rand -base64 32; } |
    secret_to "$SERVICE_UID" /dev/stdin "$1/chat-relay.keys"
}
if [[ "$NODE_BOOT_WORLD" == 1 ]]; then
  # The runtime login pins logging off on its relay connections (migration 0122).
  psql_admin oteryn_node_boot <<'SQL'
GRANT SET ON PARAMETER log_parameter_max_length, log_statement, log_min_duration_statement TO nb_runtime;
SQL
  stage_chat_relay_keys "$BASE/node/secrets"
fi
printf '%s\n' "$CONTROL_PASSWORD" > "$WORK/control-password"
printf '%s\n' "$RUNTIME_PASSWORD" > "$WORK/runtime-password"
secret_to root "$WORK/control-password" "$BASE/ops/pg-password"
secret_to root "$WP5_PKI/db-ca.crt" "$BASE/ops/db-ca.pem"
secret_to "$SERVICE_UID" "$WORK/runtime-password" "$BASE/node/secrets/pg-password"
secret_to "$SERVICE_UID" "$WP5_PKI/db-ca.crt" "$BASE/node/secrets/db-ca.pem"
secret_to "$SERVICE_UID" "$WP5_PKI/server-ca.crt" "$BASE/node/secrets/platform-roots.pem"
if [[ "$NODE_BOOT_LIFECYCLE" == native_reference && "$NODE_BOOT_WORLD" == 1 && "$NODE_BOOT_D150_LEGACY" == 0 ]]; then
  cat "$PORTAL_E2E_OUT/certs/clients/premium.pem" "$PORTAL_E2E_OUT/certs/clients/premium.key" \
    | install_owned "$SERVICE_UID" -m 0600 /dev/stdin "$BASE/node/secrets/premium.pem"
  NODE_GAMEPLAY_ENV+=(
    "OTERYN_PREMIUM_SNAPSHOT_URL=https://127.0.0.1:$PORTAL_E2E_INTERNAL_PORT"
    "OTERYN_PREMIUM_CLIENT_IDENTITY_PEM=$BASE/node/secrets/premium.pem"
    "OTERYN_PREMIUM_PLATFORM_CA_PEM=$BASE/node/secrets/platform-roots.pem"
  )
fi
secret_to "$SERVICE_UID" "$WP5_PKI/client.crt" "$BASE/node/secrets/platform-client.crt"
secret_to "$SERVICE_UID" "$WP5_PKI/client.key" "$BASE/node/secrets/platform-client.key"
secret_to "$SERVICE_UID" "$WP5_PKI/gameplay.crt" "$BASE/node/secrets/gameplay.crt"
secret_to "$SERVICE_UID" "$WP5_PKI/gameplay.key" "$BASE/node/secrets/gameplay.key"

cat > "$WORK/ops.toml" <<TOML
[operator]
state_directory = "$BASE/state"
service_uid = $SERVICE_UID
[database]
transport_ip = "127.0.0.1"
port = $PG_PORT
tls_server_name = "db.node-boot.test"
database = "oteryn_node_boot"
username = "nb_control"
password_file = "$BASE/ops/pg-password"
root_ca_file = "$BASE/ops/db-ca.pem"
holder_slot = 1
[character]
fence_directory = "$BASE/fence-parent/fence"
authority_scope_id = "character-primary"
issuer_identity = "game-ops"
TOML
install_owned root -m 0600 "$WORK/ops.toml" "$BASE/ops/ops.toml"
# One descriptor installation time: changed facts under an unchanged
# revision are refused at boot, as D3 requires.
DESCRIPTOR_INSTALLED_AT="$(date +%s)"
# Root/client writes an atomic offset; the service can only read it. Start at
# zero on every disposable run, and keep it across the shutdown/restart probes.
if (( ${#NODE_CLOCK_FEATURES[@]} )); then
  install_owned "$(id -u)" -d -m 0755 "$BASE/qualification-clock"
  export OTERYN_QUALIFICATION_CLOCK_FILE="$BASE/qualification-clock/offset-ms"
  printf '0' > "$OTERYN_QUALIFICATION_CLOCK_FILE"
  chmod 0644 "$OTERYN_QUALIFICATION_CLOCK_FILE"
  NODE_GAMEPLAY_ENV+=("OTERYN_QUALIFICATION_CLOCK_FILE=$OTERYN_QUALIFICATION_CLOCK_FILE")
  if [[ "${OTERYN_QUALIFICATION_ECHO_PORTAL:-0}" == 1 ]]; then
    NODE_GAMEPLAY_ENV+=("OTERYN_QUALIFICATION_ECHO_PORTAL=1")
  fi
fi
fi # NODE_BOOT_REUSE_STACK == 0
export NODE_BOOT_QUALIFICATION_LOG="$node_log"
start_pg_sampler
