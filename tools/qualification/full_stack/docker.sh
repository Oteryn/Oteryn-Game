#!/usr/bin/env bash
set +x
set -Eeuo pipefail
umask 077

if ! [[ ( $# == 1 && "$1" =~ ^(up|test|down)$ ) || ( $# == 2 && "$1" == pg_chaos && "$2" =~ ^S[123]$ ) ]]; then
  echo 'Usage: docker.sh up|test|down | docker.sh pg_chaos S1|S2|S3' >&2
  exit 2
fi
action=$1
scenario=${2:-}
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
GAME_SOURCE="$(cd "$here/../../.." && pwd)"
export COMPOSE_PROJECT_NAME="${COMPOSE_PROJECT_NAME:-ofs-$$}"
[[ "$COMPOSE_PROJECT_NAME" =~ ^[a-z0-9][a-z0-9_-]*$ ]] || { echo 'Invalid COMPOSE_PROJECT_NAME' >&2; exit 2; }
state_root="${XDG_RUNTIME_DIR:-${TMPDIR:-/tmp}}/oteryn-full-stack-$(id -u)"
mkdir -m 0700 -p -- "$state_root"
[[ -O "$state_root" && ! -L "$state_root" ]] || { echo 'Unsafe full-stack state directory' >&2; exit 2; }
export FULL_STACK_WORK="$state_root/$COMPOSE_PROJECT_NAME"
export FULL_STACK_UID="$(id -u)" FULL_STACK_GID="$(id -g)"
export FULL_STACK_PORTAL_DB="portal_e2e_$(printf '%s' "$COMPOSE_PROJECT_NAME" | sha256sum | cut -c1-12)"
export FULL_STACK_NPC_SHA="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["project_sha256"])' "$GAME_SOURCE/deploy/synology-game/npc-data.pin.json")"
export FULL_STACK_E2E=1 FULL_STACK_STORE=0

for name in PG_IMAGE ACCOUNT_ID SECOND_ACCOUNT_ID WORLD_ID CHANNEL_ID; do
  value="$(sed -nE "s/^readonly $name=([^[:space:]]+)$/\1/p" "$here/../node_boot/run.sh")"
  [[ -n "$value" ]]
  printf -v "$name" '%s' "$value"
done
export FULL_STACK_PG_IMAGE="$PG_IMAGE"

compose_files=(-f "$here/compose/compose.yml")
game_pg_endpoint=game-pg
if [[ "$action" == pg_chaos ]]; then
  compose_files+=(-f "$here/pg_chaos/compose.yml")
  game_pg_endpoint=game-pg-network
fi
compose() { docker compose --project-name "$COMPOSE_PROJECT_NAME" "${compose_files[@]}" "$@"; }
fixture() {
  local step=$1
  shift
  python3 "$here/compose_fixture.py" "$step" "$FULL_STACK_WORK" "$@"
}
fail() { printf 'Full-stack Compose: %s\n' "$*" >&2; return 1; }

# shellcheck source=game_node.sh
source "$here/game_node.sh"

down() {
  local list resource name failed=0
  local -a selectors
  compose --profile setup down -v --remove-orphans || failed=1
  for resource in container network volume; do
    selectors=()
    if [[ "$resource" == container ]]; then
      selectors=(-a)
      list="$(docker container ls "${selectors[@]}" --format '{{.Names}}')" || return 1
    else
      list="$(docker "$resource" ls --format '{{.Name}}')" || return 1
    fi
    while IFS= read -r name; do
      if [[ "$name" == "$COMPOSE_PROJECT_NAME-"* || "$name" == "$COMPOSE_PROJECT_NAME"_* ]]; then
        printf 'Full-stack Compose left a %s named %s\n' "$resource" "$name" >&2
        failed=1
      fi
    done <<<"$list"
    list="$(docker "$resource" ls "${selectors[@]}" \
      --filter "label=com.docker.compose.project=$COMPOSE_PROJECT_NAME" --quiet)" || return 1
    [[ -z "$list" ]] || failed=1
  done
  (( failed == 0 )) || return 1
  rm -rf -- "$FULL_STACK_WORK"
}

diagnostics() {
  local target="${FULL_STACK_ARTIFACTS:-}" log
  [[ -n "$target" ]] || target="$(mktemp -d -t full-stack-failure.XXXXXXXX)" || return
  mkdir -p -- "$target" || return
  compose logs --no-color --no-log-prefix >"$FULL_STACK_WORK/compose.log" 2>&1
  for log in "$FULL_STACK_WORK/"*.log; do
    [[ -f "$log" ]] || continue
    python3 "$here/portal/evidence.py" "$log" "$target/${log##*/}" "$FULL_STACK_WORK" \
      "${GAME_PLATFORM_REF:-}" "${GAME_PLATFORM_SHA:-}" || continue
    [[ "${log##*/}" == pytest.log ]] && cat "$target/pytest.log"
  done
  if [[ -d "$FULL_STACK_WORK/browser-evidence" ]]; then
    cp -a "$FULL_STACK_WORK/browser-evidence/." "$target/"
  fi
  printf 'Full-stack failure diagnostics: %s\n' "$target" >&2
}

cleanup() {
  local status=$?
  trap - EXIT
  set +e
  if [[ "$scenario" == S3 && -n "${chaos_toolbox:-}" ]]; then
    if ! python3 "$here/pg_chaos/scenarios.py" cleanup-drop "$chaos_pg" "$chaos_toolbox"; then
      echo 'PG_CHAOS S3 FAIL firewall cleanup in the private Game namespace' >&2
      status=1
    fi
  fi
  if [[ -n "${chaos_log_pid:-}" ]]; then
    kill "$chaos_log_pid" 2>/dev/null
    wait "$chaos_log_pid" 2>/dev/null
  fi
  if (( status != 0 )) && [[ -d "$FULL_STACK_WORK" ]]; then
    diagnostics
  fi
  # A successful explicit up hands ownership to the following test/down.
  if (( status != 0 || keep == 0 )); then
    down || status=1
  fi
  exit "$status"
}

published() { compose port "$1" "$2" | sed -n 's/^127\.0\.0\.1:\([0-9][0-9]*\)$/\1/p'; }

service_ip() {
  local id
  id="$(compose ps -q "$1")"
  docker inspect --format '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$id"
}

wait_http() {
  local url=$1 deadline=$((SECONDS + 120))
  until curl --cacert "$FULL_STACK_WORK/config/ca.pem" --silent --fail --max-time 3 --output /dev/null "$url"; do
    (( SECONDS < deadline )) || return 1
    sleep 0.5
  done
}

platform_psql() {
  compose exec -T platform-pg psql -X -qAt -U game_platform_admin -d "$FULL_STACK_PORTAL_DB" \
    -v ON_ERROR_STOP=1 "$@"
}

build_images() {
  local game_sha platform_sha context="$FULL_STACK_WORK/build"
  game_sha="$(git -C "$GAME_SOURCE" rev-parse HEAD)"
  platform_sha="$(git -C "$PLATFORM_SOURCE" rev-parse HEAD)"
  [[ "${GAME_PLATFORM_REF:-$platform_sha}" == "$platform_sha" ]] || fail 'Platform checkout does not match the requested SHA'
  printf 'Building Game %s and Platform %s production runtimes\n' "$game_sha" "$platform_sha"
  mkdir -p "$context/game" "$context/platform"
  git -C "$GAME_SOURCE" archive "$game_sha" | tar -x -C "$context/game"
  git -C "$PLATFORM_SOURCE" archive "$platform_sha" portal-rs deploy/oracle/staging.Dockerfile | tar -x -C "$context/platform"
  docker build --target runtime --build-arg "GAME_SOURCE_SHA=$game_sha" \
    -t "$COMPOSE_PROJECT_NAME-game" -f "$context/game/deploy/oracle/game.Dockerfile" "$context/game" \
    >"$FULL_STACK_WORK/build-game.log" 2>&1
  docker build --target runtime --build-arg "OTERYN_BUILD_COMMIT=$platform_sha" \
    -t "$COMPOSE_PROJECT_NAME-portal" -f "$context/platform/deploy/oracle/staging.Dockerfile" "$context/platform/portal-rs" \
    >"$FULL_STACK_WORK/build-portal.log" 2>&1
  mv -- "$context/platform/portal-rs/e2e" "$FULL_STACK_WORK/platform-e2e"
  rm -rf -- "$context"
  npm --prefix "$FULL_STACK_WORK/platform-e2e" ci --ignore-scripts --no-audit --no-fund \
    >"$FULL_STACK_WORK/npm.log" 2>&1
}

portal_start() {
  local origin label entity input https_port game_port internal_port gateway_port
  https_port="$(published edge 8443)"
  game_port="$(published edge 17181)"
  [[ -n "$https_port" && -n "$game_port" ]] || fail 'Missing published HTTPS or Game port'
  origin="https://localhost:$https_port"
  # The loopback redirect registration permits the desktop client's OS-assigned port.
  fixture portal "$origin" 'http://127.0.0.1/callback' "$WORLD_ID" "$CHANNEL_ID" \
    "$FULL_STACK_PORTAL_DB" "$ACCOUNT_ID" "$SECOND_ACCOUNT_ID"
  compose run --rm --no-deps -T platform-init migrate
  compose run --rm --no-deps -T platform-init install-legal-pages
  mkdir "$FULL_STACK_WORK/seed"
  fixture seed "$WORLD_ID" "$CHANNEL_ID" "$game_port" >"$FULL_STACK_WORK/seed-plan.tsv"
  while IFS=$'\t' read -r label entity input; do
    if ! compose run --rm --no-deps -T platform-init seed "$entity" "$input" </dev/null >"$FULL_STACK_WORK/seed/$label.json"; then
      python3 "$here/portal/evidence.py" "$FULL_STACK_WORK/seed/$label.json" "$FULL_STACK_WORK/portal-seed.log" "$FULL_STACK_WORK"
      fail "Portal seed step $label failed"
    fi
  done <"$FULL_STACK_WORK/seed-plan.tsv"

  # Publish listeners only after the generated custody paths have been appended
  # to the environment. The dynamic mappings are assigned when the service starts.
  fixture report "$FULL_STACK_PORTAL_DB" 0 0
  compose up -d --no-deps portal gateway worker
  internal_port="$(published portal 18543)"
  gateway_port="$(published portal 18090)"
  [[ -n "$internal_port" && -n "$gateway_port" ]] || fail 'Missing published Portal or Gateway port'
  fixture endpoints "$internal_port" "$gateway_port"
  wait_http "$origin/en/login" || fail 'Portal login never became ready'
  wait_http "http://127.0.0.1:$gateway_port/health" || fail 'Gateway never became ready'
  ln -s edge/mail.jsonl "$FULL_STACK_WORK/mail.jsonl"

  platform_psql -v prefix="$(<"$FULL_STACK_WORK/signup-prefix")" <<'SQL'
BEGIN;
UPDATE registration_abuse_policy SET enabled = true WHERE singleton RETURNING enabled \gset
INSERT INTO registration_password_ranges (prefix, suffixes, expires_at, complete, complete_xact)
VALUES (:'prefix', ARRAY[]::text[], now() + interval '1 hour', true, pg_current_xact_id());
COMMIT;
SQL
}

up() {
  # No existing project is adopted or overwritten. Use an explicit name for
  # separate up/test/down calls.
  [[ ! -e "$FULL_STACK_WORK" ]] || fail 'Project already has a local work directory'
  PLATFORM_SOURCE="$(cd "${PLATFORM_SOURCE:?Set PLATFORM_SOURCE to the Platform checkout}" && pwd)"
  export PLATFORM_SOURCE
  mkdir -m 0700 -- "$FULL_STACK_WORK"
  build_images
  fixture certificates
  compose up -d --wait platform-pg game-pg edge
  portal_start >"$FULL_STACK_WORK/portal-setup.log" 2>&1
  game_node_start >"$FULL_STACK_WORK/game-setup.log" 2>&1
  touch "$FULL_STACK_WORK/ready"
  printf 'Full-stack Compose project %s is ready\n' "$COMPOSE_PROJECT_NAME"
}

run_tests() {
  [[ -f "$FULL_STACK_WORK/ready" ]] || up
  export FULL_STACK_PORTAL_PG_CONTAINER="$(compose ps -q platform-pg)"
  python3 -m pytest -q -rx --tb=short -p no:cacheprovider "$here/portal" >"$FULL_STACK_WORK/pytest.log" 2>&1
  python3 "$here/portal/evidence.py" "$FULL_STACK_WORK/pytest.log" "$FULL_STACK_WORK/pytest-clean.log" "$FULL_STACK_WORK"
  cat "$FULL_STACK_WORK/pytest-clean.log"
  if [[ -n "${FULL_STACK_CLIENT_BINARY:-}" ]]; then
    FULL_STACK_CHARACTER_ID="$(game_psql -v account="$SECOND_ACCOUNT_ID" <<'SQL'
SELECT character_id FROM game_character_roots WHERE account_id = :'account'::uuid;
SQL
)" bash "$here/client/compose_client.sh" "$FULL_STACK_WORK" "$here" "$GAME_SOURCE"
  fi
}

run_pg_chaos() {
  up
  compose up -d --build chaos-tools
  local game portal pg_ip origin_port log="$FULL_STACK_WORK/pg-chaos-node.log"
  chaos_pg="$(compose ps -q game-pg)"
  chaos_toolbox="$(compose ps -q chaos-tools)"
  game="$(compose ps -q game)"
  portal="$(compose ps -q portal)"
  pg_ip="$(service_ip "$game_pg_endpoint")"
  origin_port="$(published edge 8443)"
  [[ -n "$chaos_pg" && -n "$chaos_toolbox" && -n "$game" && -n "$portal" ]]
  docker logs --follow "$game" >"$log" 2>&1 &
  chaos_log_pid=$!
  bash "$here/pg_chaos/run.sh" "$scenario" "$chaos_pg" "$log" "$FULL_STACK_WORK" \
    "$portal" "$chaos_toolbox" "$pg_ip" "$origin_port"
}

docker compose version >/dev/null || fail 'Docker Compose is required'
if [[ "$action" == down ]]; then
  down
  exit
fi
if [[ "$action" != test && -e "$FULL_STACK_WORK" ]]; then
  fail 'Project already has a local work directory'
fi
if [[ "$action" == test && -e "$FULL_STACK_WORK" && ! -f "$FULL_STACK_WORK/ready" ]]; then
  fail 'Project setup is incomplete. Run down before starting again'
fi
keep=0
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
case "$action" in
  up) up; keep=1 ;;
  test) run_tests ;;
  pg_chaos) run_pg_chaos ;;
esac
