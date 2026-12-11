#!/usr/bin/env bash
set +x
set -Eeuo pipefail
umask 077

if ! [[ ( $# == 1 && "$1" == portal ) || ( $# == 2 && "$1" == pg_chaos && "$2" =~ ^S[123]$ ) ]]; then
  echo 'Usage: run.sh portal | run.sh pg_chaos S1|S2|S3' >&2
  exit 2
fi
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
GAME_SOURCE="$(cd "$here/../../.." && pwd)"
PLATFORM_SOURCE="$(cd "${PLATFORM_SOURCE:?set PLATFORM_SOURCE to the Platform checkout}" && pwd)"
GAME_PLATFORM_REF="${GAME_PLATFORM_REF:-$(git -C "$PLATFORM_SOURCE" rev-parse HEAD)}"
export PLATFORM_SOURCE GAME_PLATFORM_REF
export FULL_STACK_E2E=1 FULL_STACK_STORE=0 OTERYN_ENV=testing APP_ENV=testing PORTAL_E2E_KEEP_DATABASE=0

# shellcheck source=../game_platform/lifecycle.sh
source "$here/../game_platform/lifecycle.sh"
# shellcheck source=game_node.sh
source "$here/game_node.sh"

WORK="$(mktemp -d)"
export FULL_STACK_WORK="$WORK"
GAME_PLATFORM_RESULT_FILE="$WORK/platform-result"
NODE_BOOT_FAILURE_LOG_DIR=''
WP5_PROJECT="full-stack-e2e-$(basename "$WORK" | tr '[:upper:].' '[:lower:]-')"
WP5_PKI="$WORK/pki"
mkdir "$WP5_PKI"
network_pid=''
cleanup() {
  local status=$?
  trap - EXIT
  set +e
  if [[ "${1:-}" == pg_chaos && "${2:-}" == S3 && -n "$game_pg_container" ]] &&
    ! python3 "$here/pg_chaos/scenarios.py" cleanup-drop "$game_pg_container"; then
    printf 'PG_CHAOS S3 FAIL firewall cleanup; reserving the disposable Game UID\n' >&2
    status=1
    if [[ -n "$game_node_user" ]]; then
      sudo -n pkill -KILL -u "$game_node_user" 2>/dev/null
      # Keep the account so a subsequent local run cannot reuse its numeric UID.
      game_node_user=''
    fi
  fi
  game_node_cleanup
  game_platform_cleanup
  if [[ -n "$network_pid" ]]; then
    kill "$network_pid" 2>/dev/null
    wait "$network_pid" 2>/dev/null
  fi
  if (( status != 0 )); then
    local artifacts="${FULL_STACK_ARTIFACTS:-}" log clean
    [[ -n "$artifacts" ]] || artifacts="$(mktemp -d -t full-stack-e2e-failure.XXXXXXXX)"
    mkdir -p "$artifacts"
    for log in "$WORK/"*.log "$WORK/platform-result" "$WORK/portal/logs/"*.log; do
      [[ -f "$log" ]] || continue
      clean="$artifacts/${log##*/}"
      python3 "$here/portal/evidence.py" "$log" "$clean" "$WORK" \
        "$GAME_PLATFORM_REF" "$GAME_PLATFORM_SHA" || continue
      if [[ "${log##*/}" == pytest.log || "${log##*/}" == platform-result ]]; then
        cat "$clean"
      fi
    done
    if [[ -d "$WORK/browser-evidence" ]]; then
      cp -a "$WORK/browser-evidence/." "$artifacts/"
    fi
    printf 'Full-stack failure diagnostics: %s\n' "$artifacts"
  fi
  rm -rf -- "$WORK"
  exit "$status"
}
exec {report_fd}>&1
trap 'cleanup "$@" >&"$report_fd"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

validate_sha() {
  [[ "$1" =~ ^[0-9a-f]{40}$ ]]
}
validate_sha "$GAME_PLATFORM_REF" || game_platform_fail preflight invalid_platform_ref
game_platform_validate

# Pass the exact-SHA artifact to the shared launcher. The node-boot prebuilt
# verifier continues to require its fixed Platform pin.
if [[ -n "${FULL_STACK_PORTAL_BINARY:-}" ]]; then
  GAME_PLATFORM_BINARY_OVERRIDE="$(realpath -e -- "$FULL_STACK_PORTAL_BINARY")"
  if [[ -n "${FULL_STACK_PORTAL_SHA256:-}" ]]; then
    [[ "$FULL_STACK_PORTAL_SHA256" =~ ^[0-9a-f]{64}$ ]] || game_platform_fail preflight invalid_portal_digest
    printf '%s  %s\n' "$FULL_STACK_PORTAL_SHA256" "$GAME_PLATFORM_BINARY_OVERRIDE" | sha256sum -c -
  fi
fi

# Reuse node boot's fixture identifiers and PostgreSQL image without executing it.
node_boot_value() {
  sed -nE "s/^readonly $1=([^[:space:]]+)$/\1/p" "$here/../node_boot/run.sh"
}
for name in PG_IMAGE ACCOUNT_ID SECOND_ACCOUNT_ID WORLD_ID CHANNEL_ID FRESH_KEY_ID RECOVERY_KEY_ID; do
  value="$(node_boot_value "$name")"
  [[ -n "$value" ]]
  printf -v "$name" '%s' "$value"
done
PG_PORT=15433
export NODE_BOOT_GAME_PORT=17181
for purpose in fresh recovery; do
  openssl genpkey -algorithm ed25519 -out "$WORK/$purpose.pem"
done
public_hex() {
  openssl pkey -in "$1" -pubout -outform DER | tail -c 32 | od -An -v -tx1 | tr -d ' \n'
}
FRESH_PUBLIC_HEX="$(public_hex "$WORK/fresh.pem")"
RECOVERY_PUBLIC_HEX="$(public_hex "$WORK/recovery.pem")"

openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 1 \
  -subj /CN=Full-Stack-Local-CA -addext 'basicConstraints=critical,CA:TRUE' \
  -addext 'keyUsage=critical,keyCertSign,cRLSign' -keyout "$WORK/ca.key" -out "$WORK/ca.pem" \
  >"$WORK/certificates.log" 2>&1
openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
  -subj /CN=localhost -keyout "$WORK/localhost.key" -out "$WORK/localhost.csr" \
  >>"$WORK/certificates.log" 2>&1
printf '%s\n' 'subjectAltName=DNS:localhost' 'extendedKeyUsage=serverAuth' >"$WORK/localhost.ext"
openssl x509 -req -in "$WORK/localhost.csr" -CA "$WORK/ca.pem" -CAkey "$WORK/ca.key" -days 1 \
  -extfile "$WORK/localhost.ext" -out "$WORK/localhost.pem" >>"$WORK/certificates.log" 2>&1

export GAME_PLATFORM_PORTAL_ENV_FILE="$WORK/portal-extra.json"
python3 - "$WORK" >"$GAME_PLATFORM_PORTAL_ENV_FILE" <<'PY'
import json
import secrets
import sys
from pathlib import Path

print(json.dumps({
    "OTERYN_PUBLIC_ORIGIN": "https://localhost:18443",
    "OTERYN_ACCOUNT_OVERVIEW_ENABLED": "true",
    "OTERYN_ACCOUNT_CREDENTIALS": "true",
    "OTERYN_CHARACTER_CREATE_WEB_ENABLED": "false",
    "OTERYN_CHARACTER_SERVICES_ENABLED": "true",
    "OTERYN_CHARACTER_SERVICES_SCHEDULE_ENABLED": "true",
    "OTERYN_CHARACTER_SERVICES_CANCEL_ENABLED": "true",
    "OTERYN_CHARACTER_SERVICES_RENAME_ENABLED": "true",
    "OTERYN_CHARACTER_SERVICES_PROJECTION_ENABLED": "true",
    "OTERYN_CHARACTER_SERVICES_EXCHANGE_ENABLED": "true",
    "OTERYN_CHARACTER_COMMANDS_ENABLED": "true",
    "PORTAL_CHARACTER_COMMANDS_ENABLED": "true",
    "PORTAL_CHARACTER_SERVICES_EXCHANGE_ENABLED": "true",
    "PORTAL_CHARACTER_SERVICES_PROJECTION_ENABLED": "true",
    "PORTAL_GAME_RESTORE_NOTICE_ENABLED": "true",
    "OTERYN_WALLET_ENABLED": "true",
    "OTERYN_LCFA_ENABLED": "true",
    "OTERYN_CHARACTER_SERVICES_COMMAND_AUTHORITY": "oteryn-game-e2e",
    "OTERYN_CHARACTER_SERVICES_PROJECTION_AUTHORITY": "oteryn-game-e2e-services",
    "PORTAL_CHARACTER_SERVICES_PROJECTION_AUTHORITY": "oteryn-game-e2e-services",
    "OTERYN_CHARACTER_COMMAND_SOURCE_AUTHORITY": "oteryn-game-e2e",
    "PORTAL_CHARACTER_COMMAND_SOURCE_AUTHORITY": "oteryn-game-e2e",
    "PORTAL_GAME_RESTORE_NOTICE_SOURCE_AUTHORITY": "oteryn-game-e2e",
    "OTERYN_LCFA_SOURCE_AUTHORITY": "oteryn-game-e2e",
    "OTERYN_CHARACTER_SERVICES_CLOCK_UNCERTAINTY_SECONDS": "5",
    "PORTAL_CHARACTER_SERVICES_CLOCK_UNCERTAINTY_SECONDS": "5",
    "PORTAL_CHARACTER_SERVICES_FRESHNESS_SECONDS": "30",
    "OTERYN_CHARACTER_RENAME_PRODUCT_ID": "full-stack-e2e.rename",
    "OTERYN_CHARACTER_RENAME_PRODUCT_VERSION": "1",
    "OTERYN_CHARACTER_RENAME_PRICE": "70",
    "PRODUCTS_ENTITLEMENTS_STORE_DELIVERY_ENABLED": "false",
    "OTERYN_SHOP_ENABLED": "false",
    "OTERYN_SHOP_TOP_UPS_ENABLED": "false",
    "OTERYN_SHOP_TEST_PAYMENTS_ENABLED": "false",
    "OTERYN_PAYMENTS_ENABLED": "false",
    "OTERYN_STRIPE_ENABLED": "false",
    "OTERYN_SMTP_HOST": "localhost",
    "OTERYN_SMTP_PORT": "18465",
    "OTERYN_SMTP_TLS_MODE": "implicit",
    "OTERYN_SMTP_USERNAME": "full-stack-e2e",
    "OTERYN_SMTP_PASSWORD": secrets.token_hex(24),
    "OTERYN_MAIL_FROM": "portal@example.invalid",
    "OTERYN_RESET_DELIVERY_KEY": secrets.token_hex(32),
    "SSL_CERT_FILE": str(Path(sys.argv[1]) / "ca.pem"),
}))
PY
npm --prefix "$PLATFORM_SOURCE/portal-rs/e2e" ci --ignore-scripts --no-audit --no-fund >"$WORK/npm.log" 2>&1
node "$here/network.mjs" >"$WORK/network.log" 2>&1 &
network_pid=$!
deadline=$((SECONDS + 15))
until [[ -f "$WORK/network-ready" ]]; do
  kill -0 "$network_pid" 2>/dev/null && (( SECONDS < deadline )) \
    || game_platform_fail preflight browser_network_not_ready
  sleep 0.2
done

evidence() {
  local message="$*"
  # The shared lifecycle appends node-boot topology details to the Portal line.
  printf 'FULL_STACK_EVIDENCE %s\n' "${message%% game_pg=*}"
}
evidence "game=$(git -C "$GAME_SOURCE" rev-parse HEAD) platform_pin=$GAME_PLATFORM_SHA platform=$GAME_PLATFORM_REF"
game_platform_start

if [[ "$1" == pg_chaos ]]; then
  game_node_start >"$WORK/game-setup.log" 2>&1
  bash "$here/pg_chaos/run.sh" "$2" "$game_pg_container" "$WORK/node.log" "$WORK" \
    "$game_base/run/control.sock" "$(id -u "$game_node_user")" "$PG_PORT"
  exit
fi

# Platform's browser fixture opens registration and primes its offline breach
# cache. Do the same only in this run's disposable Portal database. Chromium
# still solves the real signup proof and submits the real registration form.
portal_database="$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["database"])' "$WORK/portal-report.json")"
[[ "$portal_database" =~ ^portal_e2e_[0-9a-f]{12}$ ]] \
  || game_platform_fail platform invalid_registration_fixture_database
signup_prefix="$(python3 - "$WORK/new-account.json" <<'PY'
import hashlib
import json
import secrets
import sys
from pathlib import Path

password = secrets.token_urlsafe(48)
email = f"fse2e-{secrets.token_hex(12)}@example.invalid"
Path(sys.argv[1]).write_text(json.dumps({"email": email, "password": password}))
# The Portal breach cache uses the standard five-character SHA-1 range prefix.
print(hashlib.sha1(password.encode(), usedforsecurity=False).hexdigest()[:5].upper())
PY
)"
docker exec -i "$GP_PG_CONTAINER" psql -X -U game_platform_admin -d "$portal_database" \
  -v ON_ERROR_STOP=1 -v prefix="$signup_prefix" >"$WORK/signup-fixture.log" 2>&1 <<'SQL' \
  || game_platform_fail platform registration_policy_or_password_range_fixture_missing
BEGIN;
UPDATE registration_abuse_policy SET enabled = true WHERE singleton RETURNING enabled \gset
INSERT INTO registration_password_ranges (prefix, suffixes, expires_at, complete, complete_xact)
VALUES (:'prefix', ARRAY[]::text[], now() + interval '1 hour', true, pg_current_xact_id());
COMMIT;
SQL

export FULL_STACK_PORTAL_PG_CONTAINER="$GP_PG_CONTAINER"
python3 -m pytest -q --tb=short -p no:cacheprovider "$here/portal" \
  -k 'not test_character_services' >"$WORK/pytest.log" 2>&1
game_node_start >"$WORK/game-setup.log" 2>&1
python3 -m pytest -q -rx --tb=short -p no:cacheprovider "$here/portal" \
  -k 'test_character_services' >>"$WORK/pytest.log" 2>&1
python3 "$here/portal/evidence.py" "$WORK/pytest.log" "$WORK/pytest-clean.log" "$WORK"
cat "$WORK/pytest-clean.log"
