#!/usr/bin/env bash
# Provision the Platform, PostgreSQL, and node for the qualification stages.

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
    # A reused stack starts no Open PvP node, so no row that connects to one can run on it.
    if [[ "$NODE_BOOT_WORLD" == 1 && "$pvp_world" == 1 ]]; then
      echo 'NODE_BOOT_RESULT=BLOCKED reason=pvp_rows_require_fresh_stack'; exit 2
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
  python3 - "$WORK" "$PVP_WORLD_ID" "$C06_CASTER_ACCOUNT,$C06_PEER_ACCOUNT,$C12_MONK_ACCOUNT,$C02_SORCERER_ACCOUNT,$C02_DRUID_ACCOUNT,$C19B_SORCERER_ACCOUNT" "${PVP_ACCOUNT_IDS[@]}" "${BOOTSTRAP_ACCOUNTS[@]:4}" <<'PY_MP_SEED'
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
    WP5_APP_KEY PG_PORT PG_ADMIN_PASSWORD CONTROL_PASSWORD RUNTIME_PASSWORD ADMIN_URL TEST_ADMIN_URL FRESH_SEED_HEX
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
    # A node that has just ended can still be recording its exit code.
    rm -rf -- "$WORK" || { sleep 1; rm -rf -- "$WORK"; }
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
# The dispatch PostgreSQL tests accept only this admin name on the maintenance database;
# each creates and drops its own database in this disposable cluster.
# Slow and failed statements are logged with their text, so one with a password logs neither.
psql_admin postgres <<SQL
SET log_min_duration_statement = -1;
SET log_min_error_statement = panic;
CREATE ROLE oteryn_test_admin LOGIN SUPERUSER PASSWORD '$PG_ADMIN_PASSWORD';
SQL
TEST_ADMIN_URL="postgresql://oteryn_test_admin:$PG_ADMIN_PASSWORD@127.0.0.1:$PG_PORT/postgres"

capture_s16a() {
  [[ "$NODE_BOOT_WORLD" == 1 && "$NODE_BOOT_D150_LEGACY" == 0 ]] || return 0
  local selected capture_dir="${E2E_ALL_CAPTURE_DIR:-}"
  selected="$(python3 "$GAME_SOURCE/tools/qualification/node_boot/row_selection.py" S16a.client)" || return 1
  [[ "$selected" == 1 ]] || return 0
  if [[ -z "$capture_dir" ]]; then
    capture_dir="$(mktemp -d "$WORK/s16a-captures.XXXXXX")" || return 1
  fi
  # The seam stage reports this result, and client_replay.py fails only S16a.client for it.
  S16A_CAPTURE_STATUS=FAIL
  if ! E2E_ALL_CAPTURE_DIR="$capture_dir" OTERYN_TEST_POSTGRES_ADMIN_URL="$TEST_ADMIN_URL" \
    bash "$GAME_SOURCE/tools/qualification/node_boot/s16a_capture.sh"; then
    return 0
  fi
  S16A_CAPTURE_STATUS=PASS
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
  # I07.full uses the second core account. P19 uses the packet pair.
  # Seed these disposable accounts at the Platform snapshot authority before admission.
  platform_db="$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["database"])' "$WORK/portal-report.json")"
  [[ "$platform_db" =~ ^portal_e2e_[0-9a-f]{12}$ ]] || fail "invalid Premium fixture database"
  sweep_premium="$SECOND_ACCOUNT_ID"
  if [[ ",${node_boot_groups}," == *,npc_sweep,* || ",${node_boot_groups}," == *,item_sweep,* ]]; then
    sweep_premium="${EXTRA_WORLD_ACCOUNTS[4]}"
  fi
  docker exec -i "$GP_PG_CONTAINER" psql -Xq -v ON_ERROR_STOP=1 \
    -U game_platform_admin -d "$platform_db" \
    -v core_second="$SECOND_ACCOUNT_ID" -v packet_first="$PACKET_ACCOUNT_ID" \
    -v packet_second="$SECOND_PACKET_ACCOUNT_ID" -v sweep_premium="$sweep_premium" -v c12_monk="$C12_MONK_ACCOUNT" \
    -v light="$LIGHT_ACCOUNT_ID" -v e2ef5_caster="$E2EF5_CASTER_ACCOUNT" -v c17d="$C17D_ACCOUNT" \
    -v c20a="$C20A_ACCOUNT" -v p10="$P10_ACCOUNT" \
    -v c02_sorcerer="$C02_SORCERER_ACCOUNT" -v c02_druid="$C02_DRUID_ACCOUNT" -v c08="$C08_ACCOUNT" \
    -v c10="$C10_ACCOUNT" -v c17b="$C17B_ACCOUNT" \
    -v w09="$W09_ACCOUNT" -v w15c="$W15C_ACCOUNT" -v p04_400="$P04_400_ACCOUNT_ID" \
    -v p06="$P06_ACCOUNT" -v p01="$P01_ACCOUNT" -v p07="$P07_ACCOUNT" -v p02="$P02_ACCOUNT" -v p22d="$P22D_ACCOUNT" -v soulpit="$SOULPIT_ACCOUNT" -v m06="$M06_ACCOUNT" -v w16="$W16_ACCOUNT" -v g02="$G02_ACCOUNT" -v g23="$G23_ACCOUNT" -v s13_caster="$S13_CASTER_ACCOUNT" -v s13c="$S13C_ACCOUNT" -v m11a="$M11A_ACCOUNT" -v m11a_client="$M11A_CLIENT_ACCOUNT" -v m11b="$M11B_ACCOUNT" -v m11b_client="$M11B_CLIENT_ACCOUNT" -v i19="$I19_ACCOUNT" -v s04c_client="$S04C_CLIENT_ACCOUNT" \
    -v c13_owner="$C13_OWNER_ACCOUNT" -v m01_walker="$M01_WALKER_ACCOUNT" -v m01_peer="$M01_PEER_ACCOUNT" -v c03_client="$C03_CLIENT_ACCOUNT" -v c03_knight="$C03_KNIGHT_ACCOUNT" -v c03_sorcerer="$C03_SORCERER_ACCOUNT" -v c20a_client="$C20A_CLIENT_ACCOUNT" -v e05_seller="$E05_SELLER_ACCOUNT" -v e05_buyer="$E05_BUYER_ACCOUNT" -v e04_first="$E04_FIRST_ACCOUNT" -v e04_second="$E04_SECOND_ACCOUNT" -v p14_client="$P14_CLIENT_ACCOUNT" -v c17a_client="$C17A_CLIENT_ACCOUNT" -v c17b_client="$C17B_CLIENT_ACCOUNT" -v c17d_client="$C17D_CLIENT_ACCOUNT" -v s13_client_caster="$S13_CLIENT_CASTER_ACCOUNT" -v s05_bidder="$S05_BIDDER_ACCOUNT" -v n04_reporter="$N04_REPORTER_ACCOUNT" -v pvp_caster="${PVP_ACCOUNT_IDS[6]}" \
    -v pvp_adventurer="${PVP_ACCOUNT_IDS[2]}" -v pvp_consumption="${PVP_ACCOUNT_IDS[4]}" -v pvp_services="${PVP_ACCOUNT_IDS[5]}" \
    -v s04b_first="$S04B_FIRST_ACCOUNT" -v s04b_second="$S04B_SECOND_ACCOUNT" <<'SQL_PREMIUM_FIXTURE'
WITH accounts AS (
    INSERT INTO premium_authority (account_id)
    SELECT DISTINCT account_id FROM (VALUES
        (:'core_second'::uuid), (:'packet_first'::uuid), (:'packet_second'::uuid), (:'sweep_premium'::uuid), (:'c12_monk'::uuid),
        (:'light'::uuid), (:'e2ef5_caster'::uuid), (:'c17d'::uuid),
        (:'c20a'::uuid), (:'p10'::uuid),
        (:'c02_sorcerer'::uuid), (:'c02_druid'::uuid), (:'c08'::uuid), (:'c10'::uuid), (:'c17b'::uuid),
        (:'w09'::uuid), (:'w15c'::uuid), (:'p04_400'::uuid), (:'p06'::uuid), (:'p01'::uuid), (:'p07'::uuid), (:'p02'::uuid), (:'p22d'::uuid), (:'soulpit'::uuid), (:'m06'::uuid), (:'w16'::uuid), (:'g02'::uuid), (:'g23'::uuid), (:'s13_caster'::uuid), (:'s13c'::uuid), (:'m11a'::uuid), (:'m11a_client'::uuid), (:'m11b'::uuid), (:'m11b_client'::uuid), (:'i19'::uuid), (:'s04c_client'::uuid), (:'pvp_caster'::uuid),
        (:'pvp_adventurer'::uuid), (:'pvp_consumption'::uuid), (:'pvp_services'::uuid),
        (:'c13_owner'::uuid), (:'m01_walker'::uuid), (:'m01_peer'::uuid), (:'c03_client'::uuid), (:'c03_knight'::uuid), (:'c03_sorcerer'::uuid), (:'c20a_client'::uuid), (:'e05_seller'::uuid), (:'e05_buyer'::uuid), (:'e04_first'::uuid), (:'e04_second'::uuid), (:'p14_client'::uuid),
        (:'c17a_client'::uuid), (:'c17b_client'::uuid), (:'c17d_client'::uuid), (:'s13_client_caster'::uuid), (:'s05_bidder'::uuid), (:'n04_reporter'::uuid),
        (:'s04b_first'::uuid), (:'s04b_second'::uuid)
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
  if [[ "$NODE_BOOT_WORLD" == 1 ]]; then
    # G05 and G38 run client library tests inside a row; build them before the row's watchdog.
    cargo +1.100.1 test --locked -p oteryn-client-play --lib --no-run || echo "client test prebuild failed; G05.full and G38.full report it" >&2
  fi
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
    "library_corpse_item_profiles",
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
  compile_scope=$WORLD_REGIONS
  if [[ "$NODE_BOOT_WORLD_PROFILE" == full ]]; then compile_world=compile compile_scope=non-production; fi
  "${WORLD_COMPILER[@]}" "$compile_world" "$GAME_SOURCE" "$GAME_SOURCE/content/world/pins/oteryn.identity.json" "$WORK/world.otwb" "$compile_scope" > "$WORK/world-compile.json"
  PIN="$WORK/world.json"
  python3 - "$GAME_SOURCE/content/world/pins/oteryn.json" "$WORK/world-compile.json" "$PIN" "$NODE_BOOT_WORLD_PROFILE" \
    "${ENTRY_X:-32369}" "${ENTRY_Y:-32238}" <<'PY_REGION_PIN'
import json, sys
pin = json.load(open(sys.argv[1]))
compiled = json.load(open(sys.argv[2]))["digest"]
if sys.argv[4] == "full" and compiled != pin["digest"]:
    sys.exit(f"the whole bundle {compiled} is not the published {pin['digest']}")
pin["schema"] = "OTERYN_QUALIFICATION_WORLD/v1"
pin["digest"] = compiled
pin["entry_start"] = {"x": int(sys.argv[5]), "y": int(sys.argv[6]), "floor": -7}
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
SET log_min_duration_statement = -1;
SET log_min_error_statement = panic;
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
  # The coin market and gifts use their own purpose identity; the node reads DER files.
  openssl x509 -in "$WP5_PKI/server-ca.crt" -outform DER \
    | install_owned "$SERVICE_UID" -m 0600 /dev/stdin "$BASE/node/secrets/coins-roots.der"
  openssl x509 -in "$PORTAL_E2E_OUT/certs/clients/coins.pem" -outform DER \
    | install_owned "$SERVICE_UID" -m 0600 /dev/stdin "$BASE/node/secrets/coins.der"
  openssl pkey -in "$PORTAL_E2E_OUT/certs/clients/coins.key" -outform DER \
    | install_owned "$SERVICE_UID" -m 0600 /dev/stdin "$BASE/node/secrets/coins-key.der"
  python3 - "$BASE/node/secrets" "$WP5_SOURCE_AUTHORITY" "$PORTAL_E2E_INTERNAL_PORT" "$WP5_SERVER_NAME" <<'PY' \
    | install_owned "$SERVICE_UID" -m 0600 /dev/stdin "$BASE/node/secrets/coin-source.json"
import json, sys
secrets, authority, port, peer = sys.argv[1:]
print(json.dumps({
    "source_authority": authority,
    "endpoint": f"127.0.0.1:{port}",
    "peer_name": peer,
    "trust_roots_der": [f"{secrets}/coins-roots.der"],
    "client_certificate_der": f"{secrets}/coins.der",
    "client_key_der": f"{secrets}/coins-key.der",
    "market_enabled": True,
    "transfers_enabled": True,
}))
PY
  NODE_GAMEPLAY_ENV+=("OTERYN_COIN_SOURCE_CONFIG=$BASE/node/secrets/coin-source.json")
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
      "$PIN" "$BASE/world/world.otbundle" "${ENTRY_X:-32369}" "${ENTRY_Y:-32238}" 7 >> "$WORK/node.toml"
    cat >> "$WORK/node.toml" <<TOML
[chat_relay]
keys_file = "$BASE/node/secrets/chat-relay.keys"
TOML
  fi
  if [[ "${NODE_BOOT_LIFECYCLE:-}" == game_platform || "${NODE_BOOT_LIFECYCLE:-}" == native_reference ]]; then
    game_platform_config "$WORK/node.toml"
  fi
  if [[ "$NODE_BOOT_WORLD" == 1 ]]; then
    # A run without a group list always had it; the group shards run the same rows.
    cat >> "$WORK/node.toml" <<'TOML'
[premium_activation]
activation_id = "node-boot-fixture-premium"
switch_over_us = 1
TOML
  fi
  install_owned root -m 0644 "$WORK/node.toml" "$BASE/node/node.toml"
}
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

ops() { "${as_operator[@]}" env "${NODE_GAMEPLAY_ENV[@]}" "$BASE/bin/oteryn-game-ops" --config "$BASE/ops/ops.toml" "$@"; }
ops_within() { # seconds arguments: the same tool with a limit on one call
  local limit=$1; shift
  "${as_operator[@]}" timeout --kill-after=5s "${limit}s" env "${NODE_GAMEPLAY_ENV[@]}" "$BASE/bin/oteryn-game-ops" --config "$BASE/ops/ops.toml" "$@"
}
launch_node() { # PID variable, config, log
  local launched pid_file
  mkdir -p "$WORK/node-exits"
  pid_file="$(mktemp "$WORK/node-exits/launch.XXXXXX")"
  # Detached from the stage's output pipe, so the stage ends while it serves.
  # The outer shell stays the node's parent: a later stage reads the exit code it records.
  (
  (
    if [[ "$NODE_BOOT_UNPRIVILEGED" == 1 ]]; then
      # Record birth time before exec so later stages can detect PID reuse.
      local pid=$BASHPID proc_stat
      local -a fields
      IFS= read -r proc_stat < "/proc/$pid/stat"
      read -ra fields <<< "${proc_stat##*) }"
      printf '%s\n' "${fields[19]}" > "$WORK/node-pids/$pid"
    fi
    local -a activity_env=()
    if [[ -n "${4:-}" ]]; then
      activity_env+=("OTERYN_ACTIVITY_INSTANCE_ID=$4")
    fi
    exec "${as_service[@]}" env -u OTERYN_ACTIVITY_INSTANCE_ID "${NODE_GAMEPLAY_ENV[@]}" "${activity_env[@]}" "$BASE/bin/oteryn-game-server" \
      serve --config "$2" "${NODE_NPC_ARGS[@]}"
  ) < /dev/null > /dev/null 2> "$3" &
    node=$!
    rm -f -- "$WORK/node-exits/$node"
    printf '%s\n' "$node" > "$pid_file"
    code=0
    wait "$node" || code=$?
    printf '%s\n' "$code" > "$pid_file.exit"
    mv -- "$pid_file.exit" "$WORK/node-exits/$node"
  ) < /dev/null > /dev/null 2>&1 &
  for _ in $(seq 1 100); do [[ ! -s "$pid_file" ]] || break; sleep 0.1; done
  launched="$(<"$pid_file")"
  [[ -n "$launched" ]] || { fail "the node was not launched"; return 1; }
  printf -v "$1" '%s' "$launched"
}
# A node that has exited leaves its code here; a serving node has no record.
node_exited() { [[ -s "$WORK/node-exits/$1" ]]; }
node_running() { # PID, log
  node_exited "$1" || return 0
  fail "the node exited with code $(<"$WORK/node-exits/$1"): $(grep -E ' level=(error|fatal) ' "$2" | tail -n 1)"
}
node_stopped_cleanly() { # PID: the node ends within 30 seconds with exit code 0
  for _ in $(seq 1 30); do ! node_exited "$1" || break; sleep 1; done
  node_exited "$1" || { fail "the node still runs 30 seconds after the signal"; return 1; }
  [[ "$(<"$WORK/node-exits/$1")" == 0 ]] || fail "the node exited with code $(<"$WORK/node-exits/$1") after the signal"
}
soulpit_instance_enabled() {
  [[ "$NODE_BOOT_WORLD" == 1 && ";$WORLD_REGIONS;" == *";126,121;"* ]]
}
start_node() {
  local instance=
  if soulpit_instance_enabled; then instance="${1-$SOULPIT_INSTANCE_ID}"; fi
  launch_node NODE_PID "$BASE/node/node.toml" "$node_log" "$instance"
}
await_log() { # pattern seconds
  for _ in $(seq 1 "$2"); do
    grep -q "$1" "$node_log" && return 0
    # The event can precede the exit, so read the log once more before reporting it.
    if node_exited "$NODE_PID"; then
      grep -q "$1" "$node_log" && return 0
      node_running "$NODE_PID" "$node_log" || return 1
    fi
    sleep 1
  done
  fail "missing node event: $1"
}

assert_ready_activation() {
  local log=$1 database=$2 world=$3 channel=$4 deadline=$5 pid=$6 issued remaining
  local reason="content activation readback failed"
  while (( SECONDS < deadline )); do
    if grep -Fq 'BOOT_CONTENT_ACTIVATION_REFUSED' "$log"; then
      fail "content activation refused in the ready node log"
      return 1
    elif [[ $? != 1 ]]; then
      fail "could not read the ready node log"
      return 1
    fi
    node_running "$pid" "$log" || return 1
    remaining=$((deadline - SECONDS))
    (( remaining > 0 )) || break
    if issued="$(readback_seconds="$remaining" psql_admin "$database" -v world="$world" -v channel="$channel" <<'SQL'
SELECT EXISTS (
  SELECT 1 FROM game_content_activations
  WHERE world_id = :'world'::uuid AND channel_id = :'channel'::uuid
);
SQL
    )"; then
      if [[ "$issued" == t ]] && (( SECONDS < deadline )); then
        return 0
      fi
      reason="no content activation for the ready World and Channel"
    else
      reason="content activation readback failed"
    fi
    (( SECONDS < deadline )) || break
    sleep 0.2
  done
  fail "$reason"
}
