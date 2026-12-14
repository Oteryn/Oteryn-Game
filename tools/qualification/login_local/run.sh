#!/usr/bin/env bash
# RUNBOOK-1 (CP D825, packet §2.7): one local native login, Platform -> Gateway -> game node.
#
# Extends tools/qualification/node_boot: the real Platform producer in preproduction with the
# native admission issuer (mode 33a ownership, mode 34a route record), the Go gateway, one game
# node reporting runtime status, `ops assignment assign` reporting to Platform, one test account
# with one Character, and the client's native-login environment. Secrets are generated per run
# and live only in a 0700 work directory removed on exit (unless LOGIN_LOCAL_KEEP=1).
#
# Result lines: LOGIN_LOCAL_RESULT=BLOCKED|FAIL|READY|ADMITTED|WALKED.
#   READY    every service is up and the client environment is written.
#   ADMITTED the client binary printed "admitted to World ..." (non-Windows: stops there).
#   WALKED   only with operator attestation of the server step result seen in the Windows client:
#            while LOGIN_LOCAL_HOLD=1 the operator writes text containing this run's id to the
#            attestation file after the step (the walk has no machine-readable signal; see README).
# A requested client run (LOGIN_LOCAL_RUN_CLIENT=1) that does not admit ends FAIL with exit 1.
# LOGIN_LOCAL_HOST (default 127.0.0.1) is the address the client reaches the services at. A private LAN IPv4
# (NAS server + PC client) publishes the Platform and gateway over TLS (per-run LAN test CA) and binds the game node
# there; PostgreSQL and the Platform mTLS port stay on 127.0.0.1. Any other value is BLOCKED.
# Proxy mode (LOGIN_LOCAL_PUBLIC_PLATFORM_URL + LOGIN_LOCAL_PUBLIC_GATEWAY_URL, both https://host[:port], LOGIN_LOCAL_HOST
# required): an existing TLS reverse proxy (Synology DSM) fronts Platform 127.0.0.1:18564 and gateway 127.0.0.1:18565;
# no LAN listener or CA is created, the Platform's external URL is the public one, only the game node is reached directly.
# Rust stages (LOGIN_LOCAL_RUST=auto|host|container, default auto): on the host with cargo, cc and useradd; where any is
# missing (Synology DSM) the server binaries are built and run inside a pinned rust:bookworm container on the host network,
# as a numeric non-root uid (LOGIN_LOCAL_SERVICE_UID, default 64990) without a host user. Container mode has no client run.
# PHP snippets are deliberately single-quoted for the container shell; the identities are JSON text.
# shellcheck disable=SC2016,SC2089,SC2090
set -Eeuo pipefail
umask 077

# Platform main carrying U1 (>= 71bbe6c) and the native-only gateway config (Oteryn-Platform #1472).
readonly PLATFORM_SHA=3bc2d0e923db7472ec1f9b534ebe87aaffa1ef05
readonly TOPOLOGY_REVISION=login-local-v1
readonly ACCOUNT_ID=01934f10-7c00-7000-8000-0000000000a1
readonly ACCOUNT_EMAIL=login-local@example.invalid
readonly ADMISSION_KEY_ID=login-local-admission-key-1
readonly INTENT_OPERATION=01934f10-7c04-7001-805b-3b1122334499
readonly INTENT_NAME="Local Walker"
readonly INTERPRETATION=(ll-profile-1 ll-ruleset-1 ll-content-1 ll-starter-1)
readonly CHANNEL_KEY=main
readonly COMPOSE_FILE=tools/qualification/wp5_s3a/compose.yml
readonly COMPOSE_S3B=tools/qualification/wp5_s3b/compose.override.yml
readonly COMPOSE_NODE_BOOT=tools/qualification/node_boot/compose.override.yml
readonly COMPOSE_LOCAL=tools/qualification/login_local/compose.override.yml
readonly COMPOSE_LAN=tools/qualification/login_local/compose.lan.yml
readonly COMPOSE_PROXY=tools/qualification/login_local/compose.proxy.yml
readonly RUST_IMAGE=rust:1.100.1-bookworm@sha256:ade39a710ef85f3506cffcfec3e8a24ba090badef1dff2fb798f71d878833fea
readonly PG_IMAGE=postgres:18.6-bookworm@sha256:bbf83594798e144bff365a9c191c5d779f181fb3135902064ab8ff11918020fc
readonly SERVICE_USER=oteryn-login-local
readonly BASE=/srv/oteryn-login-local
readonly RUNTIME_IDENTITY=node.runtime-status.login-local.test
readonly OPS_IDENTITY=oteryn-game-ops
readonly PROJECTION_IDENTITY=oteryn-game-character-projection
readonly PROJECTION_AUTHORITY=oteryn:character-authority:login-local

blocked() { echo "LOGIN_LOCAL_RESULT=BLOCKED reason=$1"; [[ -z "${WORK:-}" || "${LOGIN_LOCAL_KEEP:-0}" == 1 ]] || rm -rf "$WORK"; exit 2; }
command -v docker >/dev/null 2>&1 || blocked docker_missing
docker info >/dev/null 2>&1 || blocked docker_daemon_unreachable
for tool in openssl sudo git; do command -v "$tool" >/dev/null 2>&1 || blocked "${tool}_missing"; done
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
  [[ "${LOGIN_LOCAL_RUN_CLIENT:-1}" != 1 ]] || blocked client_run_needs_host_rust
  SERVICE_UID="${LOGIN_LOCAL_SERVICE_UID:-64990}"
  if ! [[ "$SERVICE_UID" =~ ^[1-9][0-9]{0,9}$ ]] || (( SERVICE_UID >= 4294967295 )); then blocked service_uid_invalid; fi
fi

# Client-facing host: loopback (default, unchanged) or one private IPv4 (10/8, 172.16/12, 192.168/16).
LL_HOST="${LOGIN_LOCAL_HOST:-127.0.0.1}"
LL_LAN=0
if [[ "$LL_HOST" != 127.0.0.1 ]]; then
  octet='(0|[1-9][0-9]{0,2})'
  [[ "$LL_HOST" =~ ^$octet\.$octet\.$octet\.$octet$ ]] || blocked host_not_ipv4
  IFS=. read -r h1 h2 h3 h4 <<< "$LL_HOST"
  (( h1 < 256 && h2 < 256 && h3 < 256 && h4 < 256 )) || blocked host_not_ipv4
  if (( h1 == 10 )) || (( h1 == 172 && h2 >= 16 && h2 <= 31 )) || (( h1 == 192 && h2 == 168 )); then
    LL_LAN=1
  else
    blocked host_not_private_ipv4
  fi
fi

GAME_SOURCE="$(git rev-parse --show-toplevel)"
source "$GAME_SOURCE/tools/qualification/node_boot/activation_wait.sh"
NODE_ACTIVATION_WAIT_SECONDS="$(node_activation_wait_seconds "${LOGIN_LOCAL_WORLD_BUNDLE:-0}" 0)"
PLATFORM_SOURCE="${PLATFORM_SOURCE:-$GAME_SOURCE/_platform}"
[[ "$(git -C "$PLATFORM_SOURCE" rev-parse HEAD 2>/dev/null)" == "$PLATFORM_SHA" ]] || blocked exact_platform_checkout_missing

WORK="$(mktemp -d "${RUNNER_TEMP:-/tmp}/login-local.XXXXXX")"
WP5_PKI="$WORK/pki"
WP5_SCRATCH="$WORK/scratch"
mkdir -p "$WP5_PKI" "$WP5_SCRATCH"
# F7: Platform's isolatedConnection() refuses MySQL outside APP_ENV=testing, so preproduction topology
# issuance runs against a retained per-run SQLite fixture. The Platform guard requires the file to be a
# regular file at <tmp>/oteryn-native-topology-<hex>/oteryn-native-topology.sqlite inside the container;
# the host side lives in the 0700 work directory and is bind-mounted there (www-data uid 33 needs write
# access to the directory; the 0700 parent keeps other host users out).
LL_TOPOLOGY_HEX="$(openssl rand -hex 8)"
LL_TOPOLOGY_DIR="$WORK/topology-db"
mkdir -p "$LL_TOPOLOGY_DIR"
: > "$LL_TOPOLOGY_DIR/oteryn-native-topology.sqlite"
chmod 0777 "$LL_TOPOLOGY_DIR"
chmod 0666 "$LL_TOPOLOGY_DIR/oteryn-native-topology.sqlite"
LL_TOPOLOGY_SQLITE="/tmp/oteryn-native-topology-$LL_TOPOLOGY_HEX/oteryn-native-topology.sqlite"
WP5_PORT="${LOGIN_LOCAL_PLATFORM_MTLS_PORT:-18563}"
LL_PLATFORM_HTTP_PORT="${LOGIN_LOCAL_PLATFORM_HTTP_PORT:-18564}"
LL_GATEWAY_PORT="${LOGIN_LOCAL_GATEWAY_PORT:-18565}"
GAME_PORT="${LOGIN_LOCAL_GAME_PORT:-17281}"
# Compose publish specs: loopback plain HTTP by default; in LAN mode nginx publishes TLS on the LAN IP instead.
LL_PLATFORM_PUBLISH="127.0.0.1:$LL_PLATFORM_HTTP_PORT:8080"
LL_GATEWAY_PUBLISH="127.0.0.1:$LL_GATEWAY_PORT:8080"
if [[ "$LL_LAN" == 1 ]]; then
  LL_PLATFORM_PUBLISH="127.0.0.1::8080"
  LL_GATEWAY_PUBLISH="127.0.0.1::8080"
fi
LL_PLATFORM_SCHEME=http
LL_GATEWAY_SCHEME=http
LL_TLS=$LL_LAN
LL_PROXY=0
LL_PUBLIC_PLATFORM_URL="${LOGIN_LOCAL_PUBLIC_PLATFORM_URL:-}"
LL_PUBLIC_GATEWAY_URL="${LOGIN_LOCAL_PUBLIC_GATEWAY_URL:-}"
if [[ -n "$LL_PUBLIC_PLATFORM_URL$LL_PUBLIC_GATEWAY_URL" ]]; then
  [[ -n "$LL_PUBLIC_PLATFORM_URL" && -n "$LL_PUBLIC_GATEWAY_URL" ]] || blocked public_url_pair_required
  [[ "$LL_LAN" == 1 ]] || blocked host_required_for_public_urls
  for public_url in "$LL_PUBLIC_PLATFORM_URL" "$LL_PUBLIC_GATEWAY_URL"; do
    [[ "$public_url" =~ ^https://[A-Za-z0-9]([A-Za-z0-9.-]*[A-Za-z0-9])?(:[0-9]{1,5})?$ ]] || blocked public_url_not_https
    # The client's Url::parse rejects ports outside 1..65535; refuse them before any service starts.
    public_port="${public_url#https://}"
    if [[ "$public_port" == *:* ]]; then
      public_port="${public_port##*:}"
      if ! [[ "$public_port" =~ ^[1-9][0-9]*$ ]] || (( public_port > 65535 )); then blocked public_url_port_out_of_range; fi
    fi
  done
  LL_PROXY=1
  LL_TLS=0
  LL_PLATFORM_PUBLISH="127.0.0.1:$LL_PLATFORM_HTTP_PORT:8447"
  LL_GATEWAY_PUBLISH="127.0.0.1:$LL_GATEWAY_PORT:8080"
  LL_PUBLIC_AUTHORITY="${LL_PUBLIC_PLATFORM_URL#https://}"
  LL_PUBLIC_PORT=443
  [[ "$LL_PUBLIC_AUTHORITY" != *:* ]] || LL_PUBLIC_PORT="${LL_PUBLIC_AUTHORITY##*:}"
  # Platform behind the reverse proxy: a loopback listener that presents the public authority over https to PHP, so
  # Laravel generates the public https URLs (issuer, authorize, redirect) without trusting any forwarded header.
  LL_PROXY_CONF="$WORK/nginx-proxy"
  mkdir -m 0755 "$LL_PROXY_CONF"
  cat > "$LL_PROXY_CONF/proxy.conf" <<NGINX
server {
    listen 8447;
    client_max_body_size 16k;
    location ^~ /internal/ { return 404; }
    location / {
        include /etc/nginx/fastcgi_params;
        fastcgi_pass platform:9000;
        fastcgi_param SCRIPT_FILENAME /var/www/platform/public/index.php;
        fastcgi_param SCRIPT_NAME /index.php;
        fastcgi_param HTTPS on;
        fastcgi_param HTTP_HOST "$LL_PUBLIC_AUTHORITY";
        fastcgi_param SERVER_NAME "${LL_PUBLIC_AUTHORITY%%:*}";
        fastcgi_param SERVER_PORT $LL_PUBLIC_PORT;
        fastcgi_param HTTP_X_FORWARDED_PROTO "";
        fastcgi_param HTTP_X_FORWARDED_HOST "";
        fastcgi_param HTTP_X_FORWARDED_PORT "";
        fastcgi_param HTTP_X_FORWARDED_FOR "";
        fastcgi_param HTTP_FORWARDED "";
        fastcgi_read_timeout 10s;
    }
}
NGINX
  export LL_PROXY_CONF LL_PUBLIC_PLATFORM_URL LL_PUBLIC_AUTHORITY
fi
LL_PLATFORM_URL="http://$LL_HOST:$LL_PLATFORM_HTTP_PORT"
LL_GATEWAY_URL="http://$LL_HOST:$LL_GATEWAY_PORT"
if [[ "$LL_TLS" == 1 ]]; then
  LL_PLATFORM_URL="https://$LL_HOST:$LL_PLATFORM_HTTP_PORT"
  LL_GATEWAY_URL="https://$LL_HOST:$LL_GATEWAY_PORT"
elif [[ "$LL_PROXY" == 1 ]]; then
  LL_PLATFORM_URL="$LL_PUBLIC_PLATFORM_URL"
  LL_GATEWAY_URL="$LL_PUBLIC_GATEWAY_URL"
fi
PG_PORT="${LOGIN_LOCAL_PG_PORT:-15533}"
WP5_PROJECT="loginlocal${GITHUB_RUN_ID:-local}${GITHUB_RUN_ATTEMPT:-1}"
WP5_DB_PASSWORD="$(openssl rand -hex 24)"
WP5_DB_ROOT_PASSWORD="$(openssl rand -hex 24)"
WP5_APP_KEY="base64:$(openssl rand -base64 32 | tr -d '\n')"
WP5_TOPOLOGY_REVISION="$TOPOLOGY_REVISION"
WP5_FSYNC_FAULT=none
PG_CONTAINER="${WP5_PROJECT}-postgres"
RUST_CONTAINER="${WP5_PROJECT}-rust"
PG_ADMIN_PASSWORD="$(openssl rand -hex 24)"
CONTROL_PASSWORD="$(openssl rand -hex 24)"
RUNTIME_PASSWORD="$(openssl rand -hex 24)"
ACCOUNT_PASSWORD="$(openssl rand -hex 16)"
LL_SERVICE_TOKEN="$(openssl rand -hex 32)"
LL_SERVICE_TOKEN_SHA256="$(printf '%s' "$LL_SERVICE_TOKEN" | openssl dgst -sha256 -r | cut -d ' ' -f 1)"
LL_ADMISSION_KEY_ID="$ADMISSION_KEY_ID"
# Placeholders until the Registry issues the topology; the Platform is recreated with the real scope.
LL_RUNTIME_STATUS_IDENTITIES='{}'
LL_SCOPE_ASSIGNMENT_IDENTITIES='{}'
LL_ACCOUNT_CHARACTERS_IDENTITIES="[\"CN=$PROJECTION_IDENTITY\"]"
LL_ACCOUNT_CHARACTERS_SOURCE_AUTHORITY="$PROJECTION_AUTHORITY"
export GAME_SOURCE PLATFORM_SOURCE WP5_PKI WP5_SCRATCH WP5_PORT WP5_PROJECT WP5_DB_PASSWORD WP5_DB_ROOT_PASSWORD
export LL_TOPOLOGY_HEX LL_TOPOLOGY_DIR
export WP5_APP_KEY WP5_TOPOLOGY_REVISION WP5_FSYNC_FAULT LL_PLATFORM_HTTP_PORT LL_GATEWAY_PORT LL_PLATFORM_PUBLISH LL_GATEWAY_PUBLISH
export LL_HOST LL_PROXY
export LL_SERVICE_TOKEN LL_SERVICE_TOKEN_SHA256 LL_ADMISSION_KEY_ID LL_RUNTIME_STATUS_IDENTITIES LL_SCOPE_ASSIGNMENT_IDENTITIES
export LL_ACCOUNT_CHARACTERS_IDENTITIES LL_ACCOUNT_CHARACTERS_SOURCE_AUTHORITY
NODE_PID=""
result=FAIL

compose() {
  local lan=()
  [[ "$LL_TLS" != 1 ]] || lan=(--file "$GAME_SOURCE/$COMPOSE_LAN")
  [[ "$LL_PROXY" != 1 ]] || lan=(--file "$GAME_SOURCE/$COMPOSE_PROXY")
  docker compose --project-name "$WP5_PROJECT" --file "$GAME_SOURCE/$COMPOSE_FILE" --file "$GAME_SOURCE/$COMPOSE_S3B" \
    --file "$GAME_SOURCE/$COMPOSE_NODE_BOOT" --file "$GAME_SOURCE/$COMPOSE_LOCAL" "${lan[@]}" "$@"
}
evidence() { printf 'LOGIN_LOCAL_EVIDENCE %s\n' "$*"; }
# Writes a command's output to $1 only when it succeeds, and never replaces an earlier successful capture.
capture() {
  local out=$1
  shift
  [[ ! -s "$out" ]] || return 0
  if "$@" > "$out.partial" 2>&1; then mv "$out.partial" "$out"; else rm -f "$out.partial"; fi
}
# Failure evidence for KEEP=1, taken before anything is torn down: per-service logs and state.
capture_failure_evidence() {
  local dir="$WORK/evidence" service id
  mkdir -p "$dir"
  capture "$dir/compose-ps.txt" compose ps --all
  for service in $(compose ps --all --services 2>/dev/null); do
    capture "$dir/compose-$service.log" compose logs --no-color --timestamps "$service"
    id="$(compose ps --all --quiet "$service" 2>/dev/null | head -n 1)"
    [[ -z "$id" ]] || capture "$dir/compose-$service.state.json" docker inspect --format '{{json .State}}' "$id"
  done
  capture "$dir/postgres.log" docker logs --timestamps "$PG_CONTAINER"
  capture "$dir/postgres.state.json" docker inspect --format '{{json .State}}' "$PG_CONTAINER"
  evidence "failure_logs=$dir"
}
cleanup() {
  local rc=$?
  # A signal exits non-zero even if the interrupted command had succeeded.
  [[ -z "${1:-}" ]] || rc=$1
  # One teardown and one result line, also when a signal is followed by the EXIT trap.
  trap - EXIT INT TERM
  if [[ "${LOGIN_LOCAL_KEEP:-0}" == 1 && "$rc" != 0 && -n "${WORK:-}" ]]; then
    capture_failure_evidence || true
  fi
  if [[ "${LOGIN_LOCAL_KEEP:-0}" != 1 ]]; then
    [[ -z "$NODE_PID" ]] || sudo kill -TERM "$NODE_PID" 2>/dev/null || true
    [[ "$LL_RUST" != host ]] || sudo pkill -TERM -u "$SERVICE_USER" 2>/dev/null || true
    docker rm --force "$RUST_CONTAINER" >/dev/null 2>&1 || true
    compose down --volumes --remove-orphans --timeout 15 >/dev/null 2>&1 || true
    docker rm --force --volumes "$PG_CONTAINER" >/dev/null 2>&1 || true
    sudo rm -rf "$BASE" || true
    rm -rf "$WORK"
    evidence "cleanup=complete"
  else
    evidence "cleanup=skipped work=$WORK (contains per-run secrets; remove it yourself)"
  fi
  echo "LOGIN_LOCAL_RESULT=$result"
  exit "$rc"
}
trap cleanup EXIT
trap 'cleanup 130' INT
trap 'cleanup 143' TERM

make_ca() { openssl req -x509 -newkey rsa:2048 -sha256 -nodes -days 1 -subj "/CN=$2" -keyout "$WP5_PKI/$1.key" -out "$WP5_PKI/$1.crt" >/dev/null 2>&1; }
make_leaf() {
  local prefix=$1 subject=$2 ca=$3 usage=$4 san=${5:-}
  openssl req -new -newkey rsa:2048 -nodes -sha256 -subj "/CN=$subject" -keyout "$WP5_PKI/$prefix.key" -out "$WP5_PKI/$prefix.csr" >/dev/null 2>&1
  printf 'basicConstraints=CA:FALSE\nkeyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=%s\n' "$usage" > "$WP5_PKI/$prefix.ext"
  [[ -z "$san" ]] || printf 'subjectAltName=%s\n' "$san" >> "$WP5_PKI/$prefix.ext"
  openssl x509 -req -sha256 -days 1 -in "$WP5_PKI/$prefix.csr" -CA "$WP5_PKI/$ca.crt" -CAkey "$WP5_PKI/$ca.key" \
    -CAcreateserial -extfile "$WP5_PKI/$prefix.ext" -out "$WP5_PKI/$prefix.crt" >/dev/null 2>&1
}
make_ca server-ca login-local-server-ca
make_ca client-ca login-local-client-ca
make_ca db-ca login-local-db-ca
make_leaf server source.test server-ca serverAuth DNS:source.test
make_leaf db db.login-local.test db-ca serverAuth DNS:db.login-local.test
# Four distinct mTLS identities with distinct keys: evidence (also the Character intent),
# node-host runtime status, ownership authority (ops), Character projection -- never shared
# (runtime-status contract §3, projection contract §3).
make_leaf client oteryn-game-native-evidence client-ca clientAuth
cp "$WP5_PKI/client.crt" "$WP5_PKI/intent-client.crt"
cp "$WP5_PKI/client.key" "$WP5_PKI/intent-client.key"
make_leaf runtime-status "$RUNTIME_IDENTITY" client-ca clientAuth "DNS:$RUNTIME_IDENTITY"
python3 "$GAME_SOURCE/tools/qualification/login_local/runtime_identity.py" \
  "$WP5_PKI/runtime-status.crt" "$RUNTIME_IDENTITY" "$WP5_PKI/runtime-status-map.conf"
make_leaf ops-authority "$OPS_IDENTITY" client-ca clientAuth
make_leaf projection "$PROJECTION_IDENTITY" client-ca clientAuth
# Gateway -> Platform upstream: nginx serves TLS (SAN nginx) from a test CA the gateway trusts via SSL_CERT_FILE.
make_ca platform-upstream-ca login-local-platform-upstream-ca
make_leaf platform-upstream nginx platform-upstream-ca serverAuth DNS:nginx
chmod 644 "$WP5_PKI/platform-upstream-ca.crt"
LL_NO_SYSTEM_ROOTS="$WORK/no-system-roots"
mkdir -m 0755 "$LL_NO_SYSTEM_ROOTS"
export LL_NO_SYSTEM_ROOTS
# LAN mode: nginx terminates TLS for the Platform and gateway on the LAN IP (the client refuses plain http for
# non-loopback hosts, crates/platform-client). A per-run LAN test CA signs it; the PC imports only that CA.
GAMEPLAY_SAN=DNS:localhost
LL_LAN_PKI="$WORK/lan-pki"
if [[ "$LL_LAN" == 1 ]]; then
  GAMEPLAY_SAN="DNS:localhost,IP:$LL_HOST"
fi
if [[ "$LL_TLS" == 1 ]]; then
  make_ca lan-ca login-local-lan-ca
  make_leaf lan "$LL_HOST" lan-ca serverAuth "IP:$LL_HOST"
  mkdir -m 0755 "$LL_LAN_PKI"
  cp "$WP5_PKI/lan.crt" "$WP5_PKI/lan-ca.crt" "$LL_LAN_PKI/"
  install -m 0644 "$WP5_PKI/lan.key" "$LL_LAN_PKI/lan.key"
  chmod 644 "$WP5_PKI/lan-ca.crt"
  export LL_LAN_PKI
fi
# Gameplay listener leaf: the dev root the client trusts is this self-signed end-entity certificate.
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 1 -subj "/CN=localhost" \
  -addext "subjectAltName=$GAMEPLAY_SAN" -addext "basicConstraints=critical,CA:FALSE" \
  -addext "keyUsage=critical,digitalSignature" -addext "extendedKeyUsage=serverAuth" \
  -keyout "$WP5_PKI/gameplay.key" -out "$WP5_PKI/gameplay.crt" >/dev/null 2>&1
# Native admission issuer key: base64url Ed25519 seed file (Platform side) + public key published to Registry trust.
openssl genpkey -algorithm ed25519 -out "$WP5_PKI/admission-signing.pem" >/dev/null 2>&1
raw_hex() { tail -c 32 | od -An -v -tx1 | tr -d ' \n'; }
ADMISSION_PUBLIC_HEX="$(openssl pkey -in "$WP5_PKI/admission-signing.pem" -pubout -outform DER | raw_hex)"
ADMISSION_SEED_HEX="$(openssl pkey -in "$WP5_PKI/admission-signing.pem" -outform DER | raw_hex)"
[[ ${#ADMISSION_PUBLIC_HEX} == 64 && ${#ADMISSION_SEED_HEX} == 64 ]]
printf '%b' "$(printf '%s' "$ADMISSION_SEED_HEX" | sed 's/\(..\)/\\x\1/g')" | openssl base64 -A | tr '+/' '-_' | tr -d '=' > "$WP5_SCRATCH/signing.seed"
unset ADMISSION_SEED_HEX
evidence "pins platform=$PLATFORM_SHA topology=$TOPOLOGY_REVISION game=$(git rev-parse HEAD) app_env=preproduction"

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
[[ "$(echo 'SHOW server_version_num' | psql_admin oteryn_login_local)" == 180006 ]] || blocked postgres_version
ADMIN_URL="postgresql://oteryn_login_local_admin:$PG_ADMIN_PASSWORD@127.0.0.1:$PG_PORT/oteryn_login_local"

# Platform (preproduction) + nginx; the first start has no scope identities yet.
compose config --quiet
compose build --pull platform gateway
compose up --detach --wait db platform nginx
php_exec() { local code=$1; shift; compose exec --no-TTY --user www-data "$@" platform php -r 'require "vendor/autoload.php"; $app=require "bootstrap/app.php"; $app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap(); '"$code"; }

# Registry topology: one world row, one issued WorldId/ChannelId (uuid7, read back, never invented).
# F7: issue on the retained SQLite fixture (migrated, one world row), then mirror the issued ids and
# route columns into the Platform database, whose Registry reads the same rows.
sqlite_exec() {
  compose exec --no-TTY --user www-data -e DB_CONNECTION=sqlite -e DB_DATABASE="$LL_TOPOLOGY_SQLITE" platform php -r \
    'require "vendor/autoload.php"; $app=require "bootstrap/app.php"; $app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap(); '"$1"
}
ENSURE_WORLD='Illuminate\Support\Facades\Artisan::call("game-auth:world:ensure",["--id"=>"1","--slug"=>"login-local","--name"=>"Login Local","--region"=>"local","--host"=>"'"$LL_HOST"'","--port"=>"'"$GAME_PORT"'"]);'
php_exec "$ENSURE_WORLD"
sqlite_exec 'Illuminate\Support\Facades\Artisan::call("migrate",["--force"=>true,"--no-interaction"=>true]); '"$ENSURE_WORLD"' $r=app(App\GameAuth\Worlds\NativeTopologyRegistry::class)->issueForPreproduction(1,"'"$CHANNEL_KEY"'"); echo $r->worldId," ",$r->channelId,"\n";' | tail -n 1 > "$WORK/topology"
read -r WORLD_ID CHANNEL_ID < "$WORK/topology"
[[ "$WORLD_ID" =~ ^[0-9a-f-]{36}$ && "$CHANNEL_ID" =~ ^[0-9a-f-]{36}$ ]] || { echo "registry topology issuance failed"; exit 1; }
# Mode 34a: route record (tls_server_name must be in the gameplay certificate SAN) with native login enabled.
ROUTE_REVISION="$(sqlite_exec 'echo app(App\GameAuth\Worlds\NativeTopologyRegistry::class)->publishRouteForPreproduction(1,"'"$CHANNEL_KEY"'","'"$LL_HOST"'",'"$GAME_PORT"',"localhost",true)->routeRevision;' | tail -n 1)"
TOPOLOGY_MIRROR="$(sqlite_exec 'echo base64_encode(json_encode(["world_id"=>Illuminate\Support\Facades\DB::table("game_worlds")->where("id",1)->value("world_id"),"channel"=>(array) Illuminate\Support\Facades\DB::table("game_channels")->where("game_world_id",1)->where("channel_key","'"$CHANNEL_KEY"'")->first()]));' | tail -n 1)"
php_exec '$d=json_decode(base64_decode("'"$TOPOLOGY_MIRROR"'"),true); $c=$d["channel"]; unset($c["id"]); Illuminate\Support\Facades\DB::table("game_worlds")->where("id",1)->update(["world_id"=>$d["world_id"]]); Illuminate\Support\Facades\DB::table("game_channels")->updateOrInsert(["game_world_id"=>1,"channel_key"=>"'"$CHANNEL_KEY"'"],$c);'
unset TOPOLOGY_MIRROR
[[ "$ROUTE_REVISION" =~ ^rt\.[0-9]+\.[0-9a-f]+$ ]] || { echo "route publication failed"; exit 1; }
evidence "registry world_id=$WORLD_ID channel_id=$CHANNEL_ID route_revision=$ROUTE_REVISION native_login_enabled=true"

# Real scope identities and the Character projection feed (mode 33a off); recreate Platform with them,
# then install the issuer seed (0600, www-data).
LL_RUNTIME_STATUS_IDENTITIES="{\"$RUNTIME_IDENTITY\":[\"$WORLD_ID/$CHANNEL_ID\"]}"
LL_SCOPE_ASSIGNMENT_IDENTITIES="{\"CN=$OPS_IDENTITY\":[\"$WORLD_ID/$CHANNEL_ID\"]}"
export LL_RUNTIME_STATUS_IDENTITIES LL_SCOPE_ASSIGNMENT_IDENTITIES
compose up --detach --wait --force-recreate platform
# Generate Passport keys in the final container before OAuth use; safe to repeat.
compose exec --no-TTY --user root platform php artisan passport:keys --force
compose exec --no-TTY --user root platform chown www-data:www-data storage/oauth-private.key storage/oauth-public.key
compose exec --no-TTY --user root platform chmod 600 storage/oauth-private.key
compose exec --no-TTY --user root platform chmod 600 storage/oauth-public.key
compose exec --no-TTY --user www-data platform php artisan config:clear
# The gateway trusts exactly the per-run CA: one certificate in SSL_CERT_FILE, an empty SSL_CERT_DIR.
[[ "$(grep -c 'BEGIN CERTIFICATE' "$WP5_PKI/platform-upstream-ca.crt")" == 1 && -z "$(ls -A "$LL_NO_SYSTEM_ROOTS")" ]] \
  || { echo "gateway trust roots are not exactly the per-run CA"; exit 1; }
compose config gateway | grep -q 'SSL_CERT_DIR: /run/login-local/no-system-roots' \
  || { echo "gateway SSL_CERT_DIR is not the empty roots directory"; exit 1; }
compose up --detach --wait nginx gateway
compose exec --no-TTY --user root platform install -o www-data -g www-data -m 0600 /run/wp5/signing.seed /run/oteryn-admission/signing.seed
php_exec 'app(App\GameAuth\NativeEvidence\NativeSigningTrustRegistry::class)->publishTrustedKey(App\GameAuth\NativeEvidence\NativeEvidenceContract::FRESH_ISSUER,App\GameAuth\NativeEvidence\NativeEvidenceContract::FRESH_PROFILE,"fresh_admission","'"$ADMISSION_KEY_ID"'",hex2bin("'"$ADMISSION_PUBLIC_HEX"'"));'
ACCOUNT_PASSWORD="$ACCOUNT_PASSWORD" php_exec 'Illuminate\Support\Facades\DB::table("identities")->insert(["email"=>"'"$ACCOUNT_EMAIL"'","password"=>Illuminate\Support\Facades\Hash::make(getenv("ACCOUNT_PASSWORD")),"account_id"=>"'"$ACCOUNT_ID"'","native_security_generation"=>1,"created_at"=>now(),"updated_at"=>now()]);' --env ACCOUNT_PASSWORD
OAUTH_CLIENT_ID="$(php_exec 'Illuminate\Support\Facades\Artisan::call("game-auth:oauth-client:ensure",["--rust"=>true]); echo Illuminate\Support\Facades\Artisan::output();' | sed -n 's/.*client id: \([0-9a-f-]\{36\}\)\.[[:space:]]*$/\1/p')"
[[ "$OAUTH_CLIENT_ID" =~ ^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$ ]] \
  || { echo "oauth client id missing or invalid UUID" >&2; exit 1; }
evidence "platform_seed=account=1 admission_trust=published_public_key_only oauth_client=ensured mode=account_characters_feed"

# Shipped binaries, service user, roles, migration (as node_boot).
if [[ "$LL_RUST" == host ]]; then
  # Release: a debug node spends ~800 ms per connection poll on the full World Bundle, so
  # durability passes miss their 2 s deadline and the live session is closed.
  cargo +1.100.1 build --locked --release -p oteryn-game-server -p oteryn-client --bins
  TARGET="$GAME_SOURCE/target/release"
  sudo useradd --system --no-create-home --shell /usr/sbin/nologin "$SERVICE_USER" 2>/dev/null || true
  SERVICE_UID="$(id -u "$SERVICE_USER")"
else
  # Own target and cargo home under the ignored target/, owned by the invoking user; the binaries run in the same image.
  mkdir -p "$GAME_SOURCE/target/login-local-container/cargo-home"
  docker run --rm --user "$(id -u):$(id -g)" --volume "$GAME_SOURCE:/src" --workdir /src \
    --env CARGO_HOME=/src/target/login-local-container/cargo-home --env CARGO_TARGET_DIR=/src/target/login-local-container \
    --env RUSTUP_TOOLCHAIN=1.100.1 "$RUST_IMAGE" cargo build --locked --release -p oteryn-game-server --bins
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
  (cd "$GAME_SOURCE" && cargo +1.100.1 run --locked --release -p oteryn-world-bundle-compiler -- pin-check . "$WORK/world-bundle" > /dev/null)
  sudo install -d -o root -g root -m 0755 "$BASE/world"
  sudo install -o root -g root -m 0644 "$WORK/world-bundle/oteryn-$WB_DIGEST.otwb" "$BASE/world/world.otbundle"
fi
sudo install -o root -m 0755 "$TARGET/oteryn-game-server" "$TARGET/oteryn-game-ops" "$TARGET/oteryn-game-migrate" "$BASE/bin/"
if [[ "$LL_RUST" == host ]]; then
  OTERYN_GAME_MIGRATION_DATABASE_URL="$ADMIN_URL" "$BASE/bin/oteryn-game-migrate"
else
  # Host network: PostgreSQL, the Platform mTLS port and the LAN listener are the same addresses as on the host.
  docker run --detach --name "$RUST_CONTAINER" --network host --volume "$BASE:$BASE" --entrypoint sleep "$RUST_IMAGE" infinity >/dev/null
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
secret_to root "$WP5_PKI/server-ca.crt" "$BASE/ops/platform-roots.pem"
secret_to root "$WP5_PKI/ops-authority.crt" "$BASE/ops/authority.crt"
secret_to root "$WP5_PKI/ops-authority.key" "$BASE/ops/authority.key"
secret_to root "$WP5_PKI/runtime-status.crt" "$BASE/ops/node-runtime-status.crt"
secret_to "$SERVICE_UID" "$WORK/runtime-password" "$BASE/node/secrets/pg-password"
secret_to "$SERVICE_UID" "$WP5_PKI/db-ca.crt" "$BASE/node/secrets/db-ca.pem"
secret_to "$SERVICE_UID" "$WP5_PKI/server-ca.crt" "$BASE/node/secrets/platform-roots.pem"
secret_to "$SERVICE_UID" "$WP5_PKI/client.crt" "$BASE/node/secrets/platform-client.crt"
secret_to "$SERVICE_UID" "$WP5_PKI/client.key" "$BASE/node/secrets/platform-client.key"
secret_to "$SERVICE_UID" "$WP5_PKI/runtime-status.crt" "$BASE/node/secrets/runtime-status.crt"
secret_to "$SERVICE_UID" "$WP5_PKI/runtime-status.key" "$BASE/node/secrets/runtime-status.key"
secret_to "$SERVICE_UID" "$WP5_PKI/projection.crt" "$BASE/node/secrets/projection.crt"
secret_to "$SERVICE_UID" "$WP5_PKI/projection.key" "$BASE/node/secrets/projection.key"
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
holder_slot = 1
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
holder_slot = 2
TOML
sudo install -o root -m 0600 "$WORK/ops.toml" "$BASE/ops/ops.toml"
# assignment_epoch is declared (positive) and never raised by ops; node and report config must agree.
cat > "$WORK/report.toml" <<TOML
endpoint = "127.0.0.1:$WP5_PORT"
peer_name = "source.test"
trust_roots_file = "$BASE/ops/platform-roots.pem"
client_certificate_file = "$BASE/ops/authority.crt"
client_key_file = "$BASE/ops/authority.key"
assignment_epoch = 1
[node_certificate_files]
"$RUNTIME_IDENTITY" = "$BASE/ops/node-runtime-status.crt"
[[scope]]
world_id = "$WORLD_ID"
channel_id = "$CHANNEL_ID"
node_identities = ["$RUNTIME_IDENTITY"]
TOML
sudo install -o root -m 0600 "$WORK/report.toml" "$BASE/ops/report.toml"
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
holder_slot = 0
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
source_authority = "platform"
endpoint = "127.0.0.1:$WP5_PORT"
peer_name = "source.test"
trust_roots_file = "$BASE/node/secrets/platform-roots.pem"
client_certificate_file = "$BASE/node/secrets/platform-client.crt"
client_key_file = "$BASE/node/secrets/platform-client.key"
descriptor_revision = 1
installed_at = $DESCRIPTOR_INSTALLED_AT
[platform.runtime_status]
client_certificate_file = "$BASE/node/secrets/runtime-status.crt"
client_key_file = "$BASE/node/secrets/runtime-status.key"
assignment_epoch = 1
[platform.account_characters]
client_certificate_file = "$BASE/node/secrets/projection.crt"
client_key_file = "$BASE/node/secrets/projection.key"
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
await_log() { for _ in $(seq 1 "$2"); do grep -q "$1" "$node_log" && return 0; sleep 1; done; echo "missing node event: $1"; tail -n 40 "$node_log"; exit 1; }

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
  sudo -u "$SERVICE_USER" env "${LL_GAMEPLAY_ENV[@]}" "$BASE/bin/oteryn-game-server" serve --config "$BASE/node/node.toml" < /dev/null > /dev/null 2> "$node_log" &
else
  docker exec --user "$SERVICE_UID:$SERVICE_UID" "$RUST_CONTAINER" env "${LL_GAMEPLAY_ENV[@]}" "$BASE/bin/oteryn-game-server" serve --config "$BASE/node/node.toml" \
    < /dev/null > /dev/null 2> "$node_log" &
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

# Character from a real Platform intent; Platform verifies ownership from the projection feed (mode 33a off).
php_exec '$id=Illuminate\Support\Facades\DB::table("identities")->where("account_id","'"$ACCOUNT_ID"'")->value("id"); $code=Illuminate\Support\Facades\Artisan::call("game-auth:character-bootstrap-intent:issue",["--identity-id"=>(string)$id,"--operation-id"=>"'"$INTENT_OPERATION"'","--target-world-id"=>"'"$WORLD_ID"'","--requested-name"=>"'"$INTENT_NAME"'","--requested-sex"=>"Female","--profile-revision"=>"'"${INTERPRETATION[0]}"'","--ruleset-revision"=>"'"${INTERPRETATION[1]}"'","--content-revision"=>"'"${INTERPRETATION[2]}"'","--starter-template-revision"=>"'"${INTERPRETATION[3]}"'"]); fwrite(STDERR, Illuminate\Support\Facades\Artisan::output()); exit($code);'
ops character bootstrap --socket "$BASE/run/control.sock" --operation-id "$INTENT_OPERATION"
CHARACTER_ID="$(echo 'SELECT character_id FROM game_character_roots LIMIT 1' | psql_admin oteryn_login_local)"
[[ "$CHARACTER_ID" =~ ^[0-9a-f-]{36}$ ]] || { echo "character not created"; exit 1; }
evidence "character=1 source=platform_intent character_id=$CHARACTER_ID"
# The node publishes the account's snapshot and a watermark before the client asks Platform for a ticket.
await_log "operation=PublishAccountCharactersV1 result=accepted" 60
await_log "operation=PublishProjectionWatermarkV1 result=accepted" 60
evidence "projection snapshot=accepted watermark=accepted"

# Client environment (public values plus the per-run test password, in a 0600 file, never in the log).
CLIENT_ENV="${LOGIN_LOCAL_CLIENT_ENV:-$WORK/client.env}"
ATTEST_FILE="${LOGIN_LOCAL_WALKED_ATTEST_FILE:-$WORK/walked.attest}"
RUN_ID="$(openssl rand -hex 8)"
# A stale attestation from an earlier run must never count: clear it before READY.
rm -f "$ATTEST_FILE"
# A Windows client cannot resolve a POSIX path: emit the Windows-readable path of the dev root.
DEV_ROOT="$WP5_PKI/gameplay.crt"
if [[ "${LOGIN_LOCAL_RUN_CLIENT:-1}" != 1 ]]; then
  chmod 644 "$DEV_ROOT"
  if [[ "$LL_LAN" == 1 ]]; then
    : # the PC gets a copy next to client.env and sets OTERYN_DEV_ROOT itself (README, NAS server + PC client)
  elif [[ -n "${LOGIN_LOCAL_DEV_ROOT_WINDOWS:-}" ]]; then
    cp "$DEV_ROOT" "$LOGIN_LOCAL_DEV_ROOT_WINDOWS" 2>/dev/null || blocked dev_root_windows_path_unwritable
    DEV_ROOT="${LOGIN_LOCAL_DEV_ROOT_WINDOWS_AS_SEEN:-$LOGIN_LOCAL_DEV_ROOT_WINDOWS}"
  elif command -v wslpath >/dev/null 2>&1; then
    DEV_ROOT="$(wslpath -w "$DEV_ROOT")"
  else
    blocked dev_root_windows_path_missing
  fi
fi
{
  echo "OTERYN_PLATFORM_URL=$LL_PLATFORM_URL"
  echo "OTERYN_GATEWAY_URL=$LL_GATEWAY_URL"
  echo "OTERYN_OAUTH_CLIENT_ID=$OAUTH_CLIENT_ID"
  echo "OTERYN_WORLD=$WORLD_ID"
  echo "OTERYN_CHARACTER_ID=$CHARACTER_ID"
  echo "OTERYN_DEV_ROOT=$DEV_ROOT"
  echo "# browser sign-in at /login: $ACCOUNT_EMAIL / $ACCOUNT_PASSWORD"
} > "$CLIENT_ENV"
if [[ "$LL_LAN" == 1 ]]; then
  # The gameplay dev root is copied next to client.env; the PC sets OTERYN_DEV_ROOT to it.
  cp "$WP5_PKI/gameplay.crt" "$(dirname "$CLIENT_ENV")/login-local-gameplay.crt"
  evidence "lan host=$LL_HOST gameplay_root=$(dirname "$CLIENT_ENV")/login-local-gameplay.crt"
fi
if [[ "$LL_TLS" == 1 ]]; then
  # The PC imports this CA into the Windows trust store (README).
  LAN_CA_OUT="$(dirname "$CLIENT_ENV")/login-local-lan-ca.crt"
  install -m 0644 "$WP5_PKI/lan-ca.crt" "$LAN_CA_OUT"
  evidence "lan ca=$LAN_CA_OUT"
fi
result=READY
evidence "ready client_env=$CLIENT_ENV platform=$LL_PLATFORM_URL gateway=$LL_GATEWAY_URL"

if [[ "${LOGIN_LOCAL_RUN_CLIENT:-1}" == 1 ]]; then
  # The client opens the system browser for the OAuth sign-in; this needs an operator and a display.
  grep -v '^#' "$CLIENT_ENV" > "$WORK/client.vars"
  set -a
  # shellcheck disable=SC1091
  source "$WORK/client.vars"
  set +a
  client_rc=0
  timeout "${LOGIN_LOCAL_CLIENT_TIMEOUT:-300}" "$TARGET/oteryn-client" | tee "$WORK/client.out" || client_rc=$?
  # A requested client run that does not admit is a failed qualification, never READY.
  if ! grep -q '^Oteryn: admitted to World ' "$WORK/client.out"; then
    result=FAIL
    evidence "client did not admit (status=$client_rc); see the client output above"
    exit 1
  fi
  result=ADMITTED
fi
if [[ "${LOGIN_LOCAL_HOLD:-0}" == 1 ]]; then
  # Windows walk: after the step result is seen in the Windows client, the operator writes text containing this
  # run's id into the file below; the run then ends with WALKED. Ctrl-C without it ends with the current result.
  evidence "holding services for a Windows client; after the step result is seen write text containing run id $RUN_ID to $ATTEST_FILE (or press Ctrl-C to tear down)"
  until grep -qF "$RUN_ID" "$ATTEST_FILE" 2>/dev/null; do sleep 2; done
  result=WALKED
  evidence "walked attested_by_operator=1"
fi
