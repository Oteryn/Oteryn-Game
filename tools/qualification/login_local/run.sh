#!/usr/bin/env bash
# Local native login qualification using the pinned portal-rs E2E producer.
set -Eeuo pipefail
set +x
umask 077

GAME_SOURCE="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.." && pwd)"
LL_DIR="$GAME_SOURCE/tools/qualification/login_local"
state="${LOGIN_LOCAL_STATE_DIR:-${XDG_RUNTIME_DIR:-${TMPDIR:-/tmp}}/oteryn-login-local-$UID}"
blocked() { echo "LOGIN_LOCAL_RESULT=BLOCKED reason=$1"; exit 2; }
case "${1:-}" in
  ''|up|down) [[ $# -le 1 ]] || blocked invalid_arguments ;;
  *) blocked invalid_arguments ;;
esac
mode="${1:-qualify}"
mkdir -p -- "$state"
[[ -O "$state" && ! -L "$state" && "$(stat -c %a "$state")" == 700 ]] || blocked invalid_state_directory
if [[ "$mode" == down ]]; then
  # The supervising run owns teardown even if bootstrap is still in progress.
  : > "$state/stop"
  exec 9< "$state"
  flock --timeout 90 9 || blocked teardown_timeout
  if [[ -f "$state/retained" ]]; then
    # The record is written by this harness in its owner-only state directory.
    # shellcheck disable=SC1091
    source "$state/retained"
    bash "$LL_DIR/teardown.sh" "$WORK" "$BASE" "$PG_CONTAINER" "$PORTAL_PG_CONTAINER" "$RUST_CONTAINER" "$PORTAL_PID" "$NODE_PID"
    rm -f -- "$state/retained"
  fi
  rm -f -- "$state/stop"
  exit
fi
exec 9< "$state"
flock -n 9 || blocked stack_running
[[ ! -e "$state/retained" ]] || blocked retained_stack_requires_down
rm -f -- "$state/stop"

readonly TOPOLOGY_REVISION=login-local-portal-rs-v1
readonly ACCOUNT_EMAIL=login-local@example.invalid
readonly INTENT_NAME="Local Walker"
readonly INTERPRETATION=(ll-profile-1 ll-ruleset-1 ll-content-1 ll-starter-1)
readonly RUST_IMAGE=rust:1.100.0-bookworm@sha256:ade39a710ef85f3506cffcfec3e8a24ba090badef1dff2fb798f71d878833fea
readonly PG_IMAGE=postgres:18.6-bookworm@sha256:bbf83594798e144bff365a9c191c5d779f181fb3135902064ab8ff11918020fc
readonly SERVICE_USER=oteryn-login-local
readonly PROJECTION_AUTHORITY=oteryn-game-e2e

command -v docker >/dev/null 2>&1 || blocked docker_missing
docker info >/dev/null 2>&1 || blocked docker_daemon_unreachable
for tool in openssl sudo git cargo python3 node npm setsid; do
  command -v "$tool" >/dev/null 2>&1 || blocked "${tool}_missing"
done
RUN_CLIENT="${LOGIN_LOCAL_RUN_CLIENT:-1}"
[[ "$mode" != up ]] || RUN_CLIENT=0
# useradd lives in sbin, which is often not on a non-root PATH.
have() { command -v "$1" >/dev/null 2>&1 || [[ -x "/usr/sbin/$1" || -x "/sbin/$1" ]]; }
LL_RUST="${LOGIN_LOCAL_RUST:-auto}"
case "$LL_RUST" in
  auto)
    LL_RUST=host
    for tool in cargo cc useradd; do have "$tool" || LL_RUST=container; done
    ;;
  host) for tool in cargo cc useradd; do have "$tool" || blocked "${tool}_missing"; done ;;
  container) ;;
  *) blocked rust_mode_invalid ;;
esac
if [[ "$LL_RUST" == container ]]; then
  # The client run needs a host client binary and a browser.
  [[ "$RUN_CLIENT" != 1 ]] || blocked client_run_needs_host_rust
  SERVICE_UID="${LOGIN_LOCAL_SERVICE_UID:-64990}"
  if ! [[ "$SERVICE_UID" =~ ^[1-9][0-9]{0,9}$ ]] || (( SERVICE_UID >= 4294967295 )); then blocked service_uid_invalid; fi
fi

# shellcheck source=tools/qualification/node_boot/activation_wait.sh
source "$GAME_SOURCE/tools/qualification/node_boot/activation_wait.sh"
NODE_ACTIVATION_WAIT_SECONDS="$(node_activation_wait_seconds "${LOGIN_LOCAL_WORLD_BUNDLE:-0}" 0)"
PLATFORM_SHA="$(python3 "$GAME_SOURCE/tools/qualification/node_boot/platform_pin.py")"
readonly PLATFORM_SHA
PLATFORM_SOURCE="$(realpath "${PLATFORM_SOURCE:-$GAME_SOURCE/_platform}" 2>/dev/null)" || blocked exact_platform_checkout_missing
[[ "$(git -C "$PLATFORM_SOURCE" rev-parse HEAD 2>/dev/null)" == "$PLATFORM_SHA" ]] || blocked exact_platform_checkout_missing

LL_HOST=127.0.0.1
GAME_PORT="${LOGIN_LOCAL_GAME_PORT:-17281}"
PG_PORT="${LOGIN_LOCAL_PG_PORT:-15533}"
for port in "$GAME_PORT" "$PG_PORT"; do
  [[ "$port" =~ ^[1-9][0-9]{3,4}$ && "$port" -le 65535 ]] || blocked invalid_game_or_db_port
done
WORK="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/login-local.XXXXXX")"
RUN_ID="$(openssl rand -hex 8)"
BASE="/srv/oteryn-login-local-$RUN_ID"
WP5_PKI="$WORK/pki"
PG_CONTAINER="loginlocal-$RUN_ID-game"
RUST_CONTAINER="loginlocal-$RUN_ID-rust"
PORTAL_PG_CONTAINER="loginlocal-$RUN_ID-portal"
PORTAL_PID=''
NODE_PID=''
STOP_PID=''
STAGE_PID=''
runner_pid=$BASHPID
result=FAIL
run_stage() {
  local code=0
  setsid "$@" 9<&- &
  STAGE_PID=$!
  wait "$STAGE_PID" || code=$?
  STAGE_PID=''
  return "$code"
}
remember_stack() {
  for name in WORK BASE PG_CONTAINER PORTAL_PG_CONTAINER RUST_CONTAINER PORTAL_PID NODE_PID; do
    printf '%s=%q\n' "$name" "${!name}"
  done > "$state/retained"
}
evidence() { printf 'LOGIN_LOCAL_EVIDENCE %s\n' "$*"; }
cleanup() {
  local rc=${1:-$?}
  trap - EXIT
  trap '' INT TERM
  [[ -z "$STOP_PID" ]] || kill "$STOP_PID" 2>/dev/null || true
  [[ -z "$STAGE_PID" ]] || kill -TERM -- "-$STAGE_PID" 2>/dev/null || true
  if [[ "$mode" == qualify && "${LOGIN_LOCAL_KEEP:-0}" == 1 && ! -f "$state/stop" ]]; then
    remember_stack
    evidence "cleanup=deferred work=$WORK"
  else
    if [[ -n "${LOGIN_LOCAL_DIAGNOSTICS:-}" ]]; then
      python3 "$LL_DIR/diagnostics.py" "$WORK" "$LOGIN_LOCAL_DIAGNOSTICS" || rc=1
    fi
    if ! bash "$LL_DIR/teardown.sh" "$WORK" "$BASE" "$PG_CONTAINER" "$PORTAL_PG_CONTAINER" "$RUST_CONTAINER" "$PORTAL_PID" "$NODE_PID"; then
      remember_stack
      rc=1
      result=FAIL
    fi
  fi
  echo "LOGIN_LOCAL_RESULT=$result"
  exit "$rc"
}
trap cleanup EXIT
trap 'cleanup 130' INT
trap 'if [[ -f "$state/stop" ]]; then cleanup 0; else cleanup 143; fi' TERM
(
  exec 9<&-
  while kill -0 "$runner_pid" 2>/dev/null; do
    if [[ -f "$state/stop" ]]; then
      kill -TERM "$runner_pid"
      exit
    fi
    sleep 1
  done
) &
STOP_PID=$!
mkdir "$WP5_PKI"
PG_ADMIN_PASSWORD="$(openssl rand -hex 24)"
CONTROL_PASSWORD="$(openssl rand -hex 24)"
RUNTIME_PASSWORD="$(openssl rand -hex 24)"
ACCOUNT_PASSWORD="$(openssl rand -hex 16)"
readarray -t ids < <(python3 "$LL_DIR/portal.py" ids)
ACCOUNT_ID=${ids[0]}
WORLD_ID=${ids[1]}
CHANNEL_ID=${ids[2]}
INTENT_OPERATION=${ids[3]}
OAUTH_CLIENT_ID=${ids[4]}
evidence "pins platform=$PLATFORM_SHA topology=$TOPOLOGY_REVISION game=$(git -C "$GAME_SOURCE" rev-parse HEAD)"
make_ca() { openssl req -x509 -newkey rsa:2048 -sha256 -nodes -days 1 -subj "/CN=$2" -keyout "$WP5_PKI/$1.key" -out "$WP5_PKI/$1.crt" >/dev/null 2>&1; }
make_leaf() {
  local prefix=$1 subject=$2 ca=$3 usage=$4 san=${5:-}
  openssl req -new -newkey rsa:2048 -nodes -sha256 -subj "/CN=$subject" -keyout "$WP5_PKI/$prefix.key" -out "$WP5_PKI/$prefix.csr" >/dev/null 2>&1
  printf 'basicConstraints=CA:FALSE\nkeyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=%s\n' "$usage" > "$WP5_PKI/$prefix.ext"
  [[ -z "$san" ]] || printf 'subjectAltName=%s\n' "$san" >> "$WP5_PKI/$prefix.ext"
  openssl x509 -req -sha256 -days 1 -in "$WP5_PKI/$prefix.csr" -CA "$WP5_PKI/$ca.crt" -CAkey "$WP5_PKI/$ca.key" \
    -CAcreateserial -extfile "$WP5_PKI/$prefix.ext" -out "$WP5_PKI/$prefix.crt" >/dev/null 2>&1
}
make_ca db-ca login-local-db-ca
make_leaf db db.login-local.test db-ca serverAuth DNS:db.login-local.test
GAMEPLAY_SAN=DNS:localhost,IP:127.0.0.1
# Gameplay listener leaf: the dev root the client trusts is this self-signed end-entity certificate.
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 1 -subj "/CN=localhost" \
  -addext "subjectAltName=$GAMEPLAY_SAN" -addext "basicConstraints=critical,CA:FALSE" \
  -addext "keyUsage=critical,digitalSignature" -addext "extendedKeyUsage=serverAuth" \
  -keyout "$WP5_PKI/gameplay.key" -out "$WP5_PKI/gameplay.crt" >/dev/null 2>&1
# TLS-verified PostgreSQL 18.6 for the Game durability root.
chmod 644 "$WP5_PKI/db.crt" "$WP5_PKI/db.key"
docker run --detach --name "$PG_CONTAINER" --publish "127.0.0.1:$PG_PORT:5432" \
  --env POSTGRES_USER=oteryn_login_local_admin --env POSTGRES_PASSWORD="$PG_ADMIN_PASSWORD" --env POSTGRES_DB=postgres \
  --volume "$WP5_PKI/db.crt:/tls/db.crt:ro" --volume "$WP5_PKI/db.key:/tls/db.key:ro" --entrypoint bash "$PG_IMAGE" -c \
  'install -o postgres -m 0600 /tls/db.key /tmp/db.key && install -o postgres -m 0644 /tls/db.crt /tmp/db.crt && exec docker-entrypoint.sh postgres -c ssl=on -c ssl_cert_file=/tmp/db.crt -c ssl_key_file=/tmp/db.key' >/dev/null
chmod 600 "$WP5_PKI/db.key"
# The image's init phase runs a temporary server on the Unix socket only (listen_addresses=''), stops it and starts the
# final server; a socket probe can pass against the temporary one. Only the final server listens on TCP, so readiness is
# pg_isready plus a real query over TCP 127.0.0.1 (trusted inside the container by initdb's default pg_hba).
pg_ready=0
for _ in $(seq 1 "${LOGIN_LOCAL_PG_READY_SECONDS:-300}"); do
  if docker exec --env PGCONNECT_TIMEOUT=5 "$PG_CONTAINER" pg_isready -h 127.0.0.1 -p 5432 -U oteryn_login_local_admin -d postgres >/dev/null 2>&1 \
    && [[ "$(docker exec --env PGCONNECT_TIMEOUT=5 "$PG_CONTAINER" psql -w -h 127.0.0.1 -p 5432 -U oteryn_login_local_admin -d postgres -qAtc 'SELECT 1' 2>/dev/null)" == 1 ]]; then
    pg_ready=1
    break
  fi
  sleep 1
done
[[ "$pg_ready" == 1 ]] || { echo "postgres did not accept a TCP query"; docker logs --tail 40 "$PG_CONTAINER" 2>&1; exit 1; }
psql_admin() { docker exec -i "$PG_CONTAINER" psql -v ON_ERROR_STOP=1 -qAt -U oteryn_login_local_admin -d "$1"; }
echo "CREATE DATABASE oteryn_login_local" | psql_admin postgres
[[ "$(echo 'SHOW server_version_num' | psql_admin oteryn_login_local)" == 180006 ]] || { evidence "postgres_version_mismatch"; exit 1; }
ADMIN_URL="postgresql://oteryn_login_local_admin:$PG_ADMIN_PASSWORD@127.0.0.1:$PG_PORT/oteryn_login_local"

# Shipped binaries, service user, roles, migration (as node_boot).
if [[ "$LL_RUST" == host ]]; then
  # Release: a debug node spends ~800 ms per connection poll on the full World Bundle, so
  # durability passes miss their 2 s deadline and the live session is closed.
  packages=(-p oteryn-game-server)
  [[ "$RUN_CLIENT" != 1 ]] || packages+=(-p oteryn-client)
  cd "$GAME_SOURCE"
  CARGO_TARGET_DIR="$GAME_SOURCE/target" run_stage cargo +1.100.0 build --locked --release "${packages[@]}" --bins
  TARGET="$GAME_SOURCE/target/release"
  sudo useradd --system --no-create-home --shell /usr/sbin/nologin "$SERVICE_USER" 2>/dev/null || true
  SERVICE_UID="$(id -u "$SERVICE_USER")"
else
  # Own target and cargo home under the ignored target/, owned by the invoking user; the binaries run in the same image.
  mkdir -p "$GAME_SOURCE/target/login-local-container/cargo-home"
  run_stage docker run --rm --name "$RUST_CONTAINER" --user "$(id -u):$(id -g)" --volume "$GAME_SOURCE:/src" --workdir /src \
    --env CARGO_HOME=/src/target/login-local-container/cargo-home --env CARGO_TARGET_DIR=/src/target/login-local-container \
    --env RUSTUP_TOOLCHAIN=1.100.0 "$RUST_IMAGE" cargo build --locked --release -p oteryn-game-server --bins
  TARGET="$GAME_SOURCE/target/login-local-container/release"
fi
evidence "rust mode=$LL_RUST service_uid=$SERVICE_UID"
sudo install -d -o root -g root -m 0755 "$BASE" "$BASE/bin" "$BASE/state" "$BASE/node"
sudo install -d -o root -g root -m 0700 "$BASE/ops"
sudo install -d -o "$SERVICE_UID" -m 0700 "$BASE/fence-parent/fence" "$BASE/run"
sudo install -d -o "$SERVICE_UID" -m 0755 "$BASE/node/secrets"
# Projection epoch fence F (contract §5): outside the Character fence directory and the database, created
# with value 0 together with Platform's state, owned by the node service user (ops keeps the owner).
sudo install -d -o "$SERVICE_UID" -m 0700 "$BASE/projection"
printf '0\n' > "$WORK/epoch-fence"
sudo install -o "$SERVICE_UID" -m 0600 "$WORK/epoch-fence" "$BASE/projection/epoch-fence"
LL_GAMEPLAY_ENV=()
if [[ "${LOGIN_LOCAL_WORLD_BUNDLE:-0}" == 1 ]]; then
  # Match node_boot: the bundle needs the full item index, not the fixture room.
  # Stage only declared, hash-bound inputs; never publish unrelated siblings.
  python3 - "$GAME_SOURCE/content/spells.manifest.json" "$GAME_SOURCE" "$WORK/gameplay" "${INTERPRETATION[2]}" <<'PY_STAGE'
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
document["build_training"]["content_revision"] = sys.argv[4]
selected[manifest.relative_to(repo_root).as_posix()] = (
    json.dumps(document, sort_keys=True, separators=(",", ":")) + "\n"
).encode()
staged.mkdir(mode=0o700)
for name, data in selected.items():
    destination = staged / name
    destination.parent.mkdir(parents=True, exist_ok=True)
    destination.write_bytes(data)
PY_STAGE
  sudo install -d -o root -g root -m 0755 "$BASE/gameplay"
  sudo cp -R "$WORK/gameplay/." "$BASE/gameplay/"
  sudo chmod -R a+rX "$BASE/gameplay"
  LL_GAMEPLAY_ENV=("OTERYN_NATIVE_GAMEPLAY_MANIFEST=$BASE/gameplay/content/spells.manifest.json")
  # BUNDLE-BUILD-1: the node boots the pinned World Bundle (content/world/pins) instead of the fixture room.
  PIN="$GAME_SOURCE/content/world/pins/oteryn.json"
  WB_DIGEST="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["digest"])' "$PIN")"
  run_stage cargo +1.100.0 run --manifest-path "$GAME_SOURCE/Cargo.toml" --locked --release -p oteryn-world-bundle-compiler -- pin-check "$GAME_SOURCE" "$WORK/world-bundle" >/dev/null
  sudo install -d -o root -g root -m 0755 "$BASE/world"
  sudo install -o root -g root -m 0644 "$WORK/world-bundle/oteryn-$WB_DIGEST.otwb" "$BASE/world/world.otbundle"
fi
sudo install -o root -m 0755 "$TARGET/oteryn-game-server" "$TARGET/oteryn-game-ops" "$TARGET/oteryn-game-migrate" "$BASE/bin/"
if [[ "$LL_RUST" == host ]]; then
  OTERYN_GAME_MIGRATION_DATABASE_URL="$ADMIN_URL" "$BASE/bin/oteryn-game-migrate"
else
  # Host network: PostgreSQL, the Platform mTLS port and the LAN listener are the same addresses as on the host.
  docker run --detach --name "$RUST_CONTAINER" --network host --volume "$BASE:$BASE" --entrypoint sleep "$RUST_IMAGE" infinity 9<&- >/dev/null
  # --env NAME passes the value from this environment, not on the command line.
  OTERYN_GAME_MIGRATION_DATABASE_URL="$ADMIN_URL" docker exec --env OTERYN_GAME_MIGRATION_DATABASE_URL "$RUST_CONTAINER" "$BASE/bin/oteryn-game-migrate"
fi
psql_admin oteryn_login_local <<SQL
CREATE ROLE ll_control LOGIN PASSWORD '$CONTROL_PASSWORD' IN ROLE oteryn_game_control;
CREATE ROLE ll_runtime LOGIN PASSWORD '$RUNTIME_PASSWORD' IN ROLE oteryn_game_runtime;
GRANT CONNECT ON DATABASE oteryn_login_local TO ll_control, ll_runtime;
INSERT INTO game_control_scope_grants SELECT 'll_control', '$WORLD_ID', '$CHANNEL_ID', op FROM generate_series(1, 4) op;
INSERT INTO game_control_field_policy_grants VALUES ('ll_control', '$WORLD_ID', 'policy-ll-1');
SQL
# Match the readiness world_policy_revision with explicit control-owned non-PvP facts, as node_boot does.
# Authenticate as the granted login: SET ROLE cannot satisfy the insert guard.
docker exec -i -e PGPASSWORD="$CONTROL_PASSWORD" "$PG_CONTAINER" \
  psql -v ON_ERROR_STOP=1 -qAt -h 127.0.0.1 -U ll_control -d oteryn_login_local <<SQL
INSERT INTO game_spell_field_world_policies (world_id, world_policy_revision, world_type, protection_level, in_fight_ms, source_pin, control_role, decision_identity)
VALUES ('$WORLD_ID', 'policy-ll-1', 1, 8, 60000, '99902524e052f37574194466c2949c576e4ab269', session_user, 'login-local-qualification');
SQL
printf '%s\n' "$CONTROL_PASSWORD" > "$WORK/control-password"
printf '%s\n' "$RUNTIME_PASSWORD" > "$WORK/runtime-password"
secret_to() { sudo install -o "$1" -m 0600 "$2" "$3"; }
secret_to root "$WORK/control-password" "$BASE/ops/pg-password"
# The resync raise runs under an operator-only credential: migration 0024 grants EXECUTE on
# game_character_account_projection_resync to no runtime or control role.
printf '%s\n' "$PG_ADMIN_PASSWORD" > "$WORK/admin-password"
secret_to root "$WORK/admin-password" "$BASE/ops/pg-admin-password"
secret_to root "$WP5_PKI/db-ca.crt" "$BASE/ops/db-ca.pem"

# Build before the seed plan runs so the bootstrap intent stays fresh through activation.
cd "$PLATFORM_SOURCE/portal-rs"
run_stage cargo build --locked -p oteryn-portal
cargo metadata --format-version 1 --no-deps > "$WORK/portal-build.json"
cd "$GAME_SOURCE"
PORTAL_BINARY="$(python3 "$LL_DIR/portal.py" binary "$WORK/portal-build.json")"
if [[ -z "${PORTAL_E2E_ADMIN_DATABASE_URL:-}" ]]; then
  portal_password="$(openssl rand -hex 24)"
  POSTGRES_PASSWORD="$portal_password" docker run --detach --name "$PORTAL_PG_CONTAINER"     --publish '127.0.0.1::5432' --env POSTGRES_USER=login_local --env POSTGRES_PASSWORD postgres:18.6 >/dev/null
  portal_pg_port="$(docker port "$PORTAL_PG_CONTAINER" 5432/tcp)"
  portal_pg_port="${portal_pg_port##*:}"
  for _ in $(seq 1 "${LOGIN_LOCAL_PG_READY_SECONDS:-300}"); do
    if docker exec "$PORTAL_PG_CONTAINER" pg_isready -h 127.0.0.1 -U login_local >/dev/null 2>&1; then
      break
    fi
    sleep 1
  done
  docker exec "$PORTAL_PG_CONTAINER" pg_isready -h 127.0.0.1 -U login_local >/dev/null 2>&1 || { evidence "portal_postgres_not_ready"; exit 1; }
  export PORTAL_E2E_ADMIN_DATABASE_URL="postgresql://login_local:$portal_password@127.0.0.1:$portal_pg_port/postgres"
fi
export PORTAL_E2E_HTTP_PORT="${PORTAL_E2E_HTTP_PORT:-18080}"
export PORTAL_E2E_GATEWAY_PORT="${PORTAL_E2E_GATEWAY_PORT:-18090}"
export PORTAL_E2E_INTERNAL_PORT="${PORTAL_E2E_INTERNAL_PORT:-18543}"
export PORTAL_E2E_OUT="$WORK/portal"
export PORTAL_E2E_NATIVE_SCOPES="[\"$WORLD_ID/$CHANNEL_ID\"]"
export OTERYN_PUBLIC_ORIGIN="http://127.0.0.1:$PORTAL_E2E_HTTP_PORT"
# The pinned portal cannot enable Store delivery and restore notices together.
export PORTAL_GAME_RESTORE_NOTICE_ENABLED=false
ACCOUNT_PASSWORD="$ACCOUNT_PASSWORD" python3 "$LL_DIR/portal.py" prepare "$WORK" "$PORTAL_BINARY" \
  "$ACCOUNT_ID" "$ACCOUNT_EMAIL" "$WORLD_ID" "$CHANNEL_ID" "$GAME_PORT" "$OAUTH_CLIENT_ID" \
  "$INTENT_OPERATION" "$INTENT_NAME" "${INTERPRETATION[@]}"
PORTAL_E2E_BINARY="$WORK/portal-exec" setsid bash "$PLATFORM_SOURCE/portal-rs/e2e/start.sh" \
  --seed-plan "$WORK/seed-plan.json" 9<&- > "$WORK/portal-report.json" 2> "$WORK/portal-harness.log" &
PORTAL_PID=$!
for _ in $(seq 1 180); do
  [[ ! -s "$WORK/portal/report.json" ]] || break
  kill -0 "$PORTAL_PID" 2>/dev/null || { evidence "portal_exited"; exit 1; }
  sleep 1
done
python3 "$LL_DIR/portal.py" report "$WORK" "$BASE" "$SERVICE_UID"
# shellcheck disable=SC1091
source "$WORK/portal.vars"
secret_to "$SERVICE_UID" "$WORK/runtime-password" "$BASE/node/secrets/pg-password"
secret_to "$SERVICE_UID" "$WP5_PKI/db-ca.crt" "$BASE/node/secrets/db-ca.pem"
secret_to "$SERVICE_UID" "$WP5_PKI/gameplay.crt" "$BASE/node/secrets/gameplay.crt"
secret_to "$SERVICE_UID" "$WP5_PKI/gameplay.key" "$BASE/node/secrets/gameplay.key"

cat > "$WORK/ops.toml" <<TOML
[operator]
state_directory = "$BASE/state"
service_uid = $SERVICE_UID
[database]
transport_ip = "127.0.0.1"
port = $PG_PORT
tls_server_name = "db.login-local.test"
database = "oteryn_login_local"
username = "ll_control"
password_file = "$BASE/ops/pg-password"
root_ca_file = "$BASE/ops/db-ca.pem"
[character]
fence_directory = "$BASE/fence-parent/fence"
authority_scope_id = "character-primary"
issuer_identity = "game-ops"
[projection]
epoch_fence_file = "$BASE/projection/epoch-fence"
[projection.database]
transport_ip = "127.0.0.1"
port = $PG_PORT
tls_server_name = "db.login-local.test"
database = "oteryn_login_local"
username = "oteryn_login_local_admin"
password_file = "$BASE/ops/pg-admin-password"
root_ca_file = "$BASE/ops/db-ca.pem"
TOML
sudo install -o root -m 0600 "$WORK/ops.toml" "$BASE/ops/ops.toml"
DESCRIPTOR_INSTALLED_AT="$(date +%s)"
write_node_config() {
  MAP_REVISION=map-ll-1
  local required_gameplay_capabilities='[]'
  if [[ "${LOGIN_LOCAL_WORLD_BUNDLE:-0}" == 1 ]]; then
    MAP_REVISION="$WB_DIGEST"
    required_gameplay_capabilities='[11, 18, 21, 30]'
  fi
  cat > "$WORK/node.toml" <<TOML
[listener]
address = "$LL_HOST:$GAME_PORT"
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
tls_server_name = "db.login-local.test"
database = "oteryn_login_local"
username = "ll_runtime"
password_file = "$BASE/node/secrets/pg-password"
root_ca_file = "$BASE/node/secrets/db-ca.pem"
[character]
fence_directory = "$BASE/fence-parent/fence"
authority_scope_id = "character-primary"
issuer_identity = "game-ops"
[control]
socket_path = "$BASE/run/control.sock"
[readiness]
source_authority = "oteryn:runtime:login-local"
route_revision = "$ROUTE_REVISION"
runtime_observation_revision = "runtime-1"
ruleset_revision = "rules-ll-1"
# Quest and Task Board writers require the Character root content revision (from the
# Platform intent) to equal this one; a mismatch is ProgressionContextMismatch.
content_revision = "${INTERPRETATION[2]}"
map_revision = "$MAP_REVISION"
world_policy_revision = "policy-ll-1"
required_gameplay_capabilities = $required_gameplay_capabilities
offer_revision = "offer-ll-1"
[platform]
source_authority = "oteryn-platform-e2e"
endpoint = "$PLATFORM_ENDPOINT"
peer_name = "$PLATFORM_PEER"
trust_roots_file = "$BASE/node/secrets/platform-roots.pem"
client_certificate_file = "$BASE/node/secrets/native-evidence.crt"
client_key_file = "$BASE/node/secrets/native-evidence.key"
descriptor_revision = 1
installed_at = $DESCRIPTOR_INSTALLED_AT
[platform.bootstrap_intents]
client_certificate_file = "$BASE/node/secrets/bootstrap-intents.crt"
client_key_file = "$BASE/node/secrets/bootstrap-intents.key"
[platform.runtime_status]
client_certificate_file = "$BASE/node/secrets/runtime-status.crt"
client_key_file = "$BASE/node/secrets/runtime-status.key"
assignment_epoch = 1
[platform.account_characters]
client_certificate_file = "$BASE/node/secrets/lcfa.crt"
client_key_file = "$BASE/node/secrets/lcfa.key"
source_authority = "$PROJECTION_AUTHORITY"
epoch_fence_file = "$BASE/projection/epoch-fence"
[launch]
authorization_file = "$BASE/state/launch-a.json"
s2_authorization_file = "$BASE/state/s2-fresh-store.json"
TOML
  if [[ "${LOGIN_LOCAL_WORLD_BUNDLE:-0}" == 1 ]]; then
    python3 - "$PIN" "$BASE/world/world.otbundle" >> "$WORK/node.toml" <<'PY'
import json, sys
pin = json.load(open(sys.argv[1]))
start = pin["entry_start"]
print(f"""[world_bundle]
path = "{sys.argv[2]}"
digest = "{pin['digest']}"
project_format_version = "{pin['project_format_version']}"
world_schema_version = "{pin['world_schema_version']}"
content_revision = "{pin['content_revision']}"
production = false
start_x = {start['x']}
start_y = {start['y']}
start_floor = {start['floor']}""")
PY
  fi
  sudo install -o root -m 0644 "$WORK/node.toml" "$BASE/node/node.toml"
}
ops() {
  if [[ "$LL_RUST" == host ]]; then
    sudo env "${LL_GAMEPLAY_ENV[@]}" "$BASE/bin/oteryn-game-ops" --config "$BASE/ops/ops.toml" "$@"
  else
    docker exec "$RUST_CONTAINER" env "${LL_GAMEPLAY_ENV[@]}" "$BASE/bin/oteryn-game-ops" --config "$BASE/ops/ops.toml" "$@"
  fi
}
node_log="$WORK/node.log"
await_log() { for _ in $(seq 1 "$2"); do grep -q "$1" "$node_log" && return 0; sleep 1; done; echo "missing node event: $1"; exit 1; }

ops authorization issue --file launch-a.json --binding login-local-a
write_node_config
ops s2 issue --node-config "$BASE/node/node.toml" --file s2-fresh-store.json --namespace login-local --authorization disposable-qualification
ops character fresh-store --request fresh-store.json
ops character interpretation --profile "${INTERPRETATION[0]}" --ruleset "${INTERPRETATION[1]}" --content "${INTERPRETATION[2]}" --starter "${INTERPRETATION[3]}"
# Raise the projection epoch above F and persist F before the publisher (in the node) first sends.
PROJECTION_EPOCH="$(ops projection resync --raise-epoch true)"
[[ "$PROJECTION_EPOCH" =~ ^[1-9][0-9]*$ ]] || { echo "projection resync failed"; exit 1; }
[[ "$(sudo cat "$BASE/projection/epoch-fence")" == "$PROJECTION_EPOCH" ]] || { echo "projection epoch fence not persisted"; exit 1; }
evidence "projection resync=raised epoch=$PROJECTION_EPOCH fence=persisted"

if [[ "$LL_RUST" == host ]]; then
  sudo -u "$SERVICE_USER" env "${LL_GAMEPLAY_ENV[@]}" "$BASE/bin/oteryn-game-server" serve --config "$BASE/node/node.toml" < /dev/null > /dev/null 2> "$node_log" 9<&- &
else
  docker exec --user "$SERVICE_UID:$SERVICE_UID" "$RUST_CONTAINER" env "${LL_GAMEPLAY_ENV[@]}" "$BASE/bin/oteryn-game-server" serve --config "$BASE/node/node.toml" \
    < /dev/null > /dev/null 2> "$node_log" 9<&- &
fi
NODE_PID=$!
await_log awaiting_assignment 120
node="$(sed -n 's/.*awaiting_assignment.*node_id=\([^ "]*\).*/\1/p' "$node_log" | tail -n 1)"
revision="$(sed -n 's/.*awaiting_assignment.*registration_revision=\([^ "]*\).*/\1/p' "$node_log" | tail -n 1)"
ops content activate --request content-1.json --world "$WORLD_ID" --channel "$CHANNEL_ID" --sequence 1 --previous empty
# `assignment assign` reports ReportScopeAssignmentV1 to Platform when both configs are given.
ops assignment assign --request assign-a.json --world "$WORLD_ID" --channel "$CHANNEL_ID" --node-id "$node" --revision "$revision" \
  --node-config "$BASE/node/node.toml" --report-config "$BASE/ops/report.toml" --node-identity "$RUNTIME_IDENTITY" | tee "$WORK/assign.out"
grep -q 'report=ReportScopeAssignmentV1' "$WORK/assign.out" || { echo "assignment was not reported to Platform"; exit 1; }
await_log "event=content_activated .*activation_sequence=1 " "$NODE_ACTIVATION_WAIT_SECONDS"
# The full-world bundle prepares its map after activation and before readiness (about 70 s on the PC).
if [[ "${LOGIN_LOCAL_WORLD_BUNDLE:-0}" == 1 ]]; then
  await_log "event=world_bundle .*state=booted map_revision=sha256:$WB_DIGEST" "$NODE_ACTIVATION_WAIT_SECONDS"
  evidence "world_bundle=booted digest=$WB_DIGEST"
  # Epoch zero is created only by the Control initializer (as node_boot). Without it the
  # reset calendar is absent and the first Task Board query fails InvalidStoredState.
  epoch_result="$({
    echo 'PREPARE login_local_world_epoch(UUID, UUID, TEXT, TEXT) AS'
    cat "$GAME_SOURCE/tools/qualification/node_boot/world_epoch.sql"
    printf "EXECUTE login_local_world_epoch('%s', '%s', '%s', '%s');\n" "$WORLD_ID" "$CHANNEL_ID" "$WB_DIGEST" "$WB_DIGEST"
  } | psql_admin oteryn_login_local)"
  [[ "$epoch_result" == t ]] || { echo "World epoch initialization failed"; exit 1; }
  evidence "world_epoch=0 source=control_initializer calendar=TIBIA_SERVER_SAVE_BERLIN_06"
fi
await_log "event=readiness .*ready=true" 60
evidence "node assigned=operator report=ReportScopeAssignmentV1 assignment_epoch=1 readiness=true runtime_status=configured"

# Character from a real Platform intent; verify the exact bootstrap receipt.
ops character bootstrap --socket "$BASE/run/control.sock" --operation-id "$INTENT_OPERATION"
CHARACTER_ID="$(echo "SELECT character_id FROM game_character_operation_receipts WHERE operation_id='$INTENT_OPERATION' AND account_id='$ACCOUNT_ID'" | psql_admin oteryn_login_local)"
[[ "$CHARACTER_ID" =~ ^[0-9a-f-]{36}$ ]] || { echo "character not created"; exit 1; }
evidence "character=1 source=platform_intent character_id=$CHARACTER_ID"
# The node publishes the account's snapshot and a watermark before the client asks Platform for a ticket.
await_log "operation=PublishAccountCharactersV1 result=accepted" 60
await_log "operation=PublishProjectionWatermarkV1 result=accepted" 60
evidence "projection snapshot=accepted watermark=accepted"


CLIENT_ENV="${LOGIN_LOCAL_CLIENT_ENV:-$WORK/client.env}"
ATTEST_FILE="${LOGIN_LOCAL_WALKED_ATTEST_FILE:-$WORK/walked.attest}"
DEV_ROOT="$WP5_PKI/gameplay.crt"
if [[ -n "${LOGIN_LOCAL_DEV_ROOT_WINDOWS:-}" ]]; then
  cp "$DEV_ROOT" "$LOGIN_LOCAL_DEV_ROOT_WINDOWS"
  DEV_ROOT="${LOGIN_LOCAL_DEV_ROOT_WINDOWS_AS_SEEN:-$LOGIN_LOCAL_DEV_ROOT_WINDOWS}"
elif [[ "$RUN_CLIENT" == 0 ]] && command -v wslpath >/dev/null 2>&1; then
  DEV_ROOT="$(wslpath -w "$DEV_ROOT")"
fi
{
  printf 'OTERYN_PLATFORM_URL=%s\n' "$LL_PLATFORM_URL"
  printf 'OTERYN_GATEWAY_URL=%s\n' "$LL_GATEWAY_URL"
  printf 'OTERYN_OAUTH_CLIENT_ID=%s\n' "$OAUTH_CLIENT_ID"
  printf 'OTERYN_WORLD=%s\n' "$WORLD_ID"
  printf 'OTERYN_CHARACTER_ID=%s\n' "$CHARACTER_ID"
  printf 'OTERYN_DEV_ROOT=%s\n' "$DEV_ROOT"
  printf '# browser sign-in at /login: %s / %s\n' "$ACCOUNT_EMAIL" "$ACCOUNT_PASSWORD"
} > "$WORK/client.env"
if [[ "$CLIENT_ENV" != "$WORK/client.env" ]]; then
  install -m 0600 "$WORK/client.env" "$CLIENT_ENV"
fi
result=READY
evidence "ready client_env=$CLIENT_ENV platform=$LL_PLATFORM_URL gateway=$LL_GATEWAY_URL"
if [[ "$mode" == up ]]; then
  grep '^OTERYN_' "$WORK/client.env"
  echo 'LOGIN_LOCAL_UP=READY'
  wait -n "$NODE_PID" "$PORTAL_PID" || true
  result=FAIL
  exit 1
fi

admission_committed() {
  local joined
  joined="$(psql_admin oteryn_login_local <<SQL
SELECT count(*) FROM game_durability_fresh_admission_receipts
WHERE account_id='$ACCOUNT_ID' AND character_id='$CHARACTER_ID'
AND world_id='$WORLD_ID' AND channel_id='$CHANNEL_ID';
SQL
)"
  [[ "$joined" =~ ^[1-9][0-9]*$ ]]
}

if [[ "$RUN_CLIENT" == 1 ]]; then
  export OTERYN_PLATFORM_URL="$LL_PLATFORM_URL" OTERYN_GATEWAY_URL="$LL_GATEWAY_URL"
  export OTERYN_OAUTH_CLIENT_ID="$OAUTH_CLIENT_ID" OTERYN_WORLD="$WORLD_ID"
  export OTERYN_CHARACTER_ID="$CHARACTER_ID" OTERYN_DEV_ROOT="$DEV_ROOT"
  client_rc=0
  timeout "${LOGIN_LOCAL_CLIENT_TIMEOUT:-300}" "$TARGET/oteryn-client" | tee "$WORK/client.out" || client_rc=$?
  if ! admission_committed; then
    result=FAIL
    evidence "client did not admit (status=$client_rc)"
    exit 1
  fi
  evidence "admission=committed character_id=$CHARACTER_ID"
  result=ADMITTED
fi
if [[ "${LOGIN_LOCAL_HOLD:-0}" == 1 ]]; then
  evidence "holding services for walk evidence; write run id $RUN_ID to $ATTEST_FILE after the joined character takes a step"
  until grep -qF "$RUN_ID" "$ATTEST_FILE" 2>/dev/null; do
    kill -0 "$PORTAL_PID" "$NODE_PID" 2>/dev/null || exit 1
    sleep 2
  done
  admission_committed || { result=FAIL; exit 1; }
  evidence "walked attested_by_operator=1"
  result=PASS
fi
