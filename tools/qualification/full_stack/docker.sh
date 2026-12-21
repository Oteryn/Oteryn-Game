#!/usr/bin/env bash
set +x
set -Eeuo pipefail
umask 077

if ! [[ ( $# == 1 && "$1" =~ ^(up|test|down|build)$ ) || ( $# == 2 && "$1" == pg_chaos && "$2" =~ ^S[123]$ ) ]]; then
  echo 'Usage: docker.sh up|test|down|build | docker.sh pg_chaos S1|S2|S3' >&2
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

canonical_fixture_compose=(docker compose --project-name "$COMPOSE_PROJECT_NAME" -f "$here/compose/compose.yml")
compose_files=(-f "$here/compose/compose.yml")
case "${FULL_STACK_CAPACITY_PARK_PACING_DIAGNOSTICS:-0}" in
  0) ;;
  1)
    [[ "$COMPOSE_PROJECT_NAME" == ofs-capacity-* &&
       "${FULL_STACK_CAPACITY_ACCOUNTS:-}" =~ ^[12]$ &&
       ("${FULL_STACK_IMAGES:-}" == ghcr || "${FULL_STACK_PREBUILT:-0}" == 1) &&
       "$action" =~ ^(up|down)$ ]] || { echo "Pacing receipts require an isolated prebuilt parking canary" >&2; exit 2; }
    compose_files+=(-f "$here/compose/parking-pacing-diagnostics.yml")
    ;;
  *) exit 2 ;;
esac
game_pg_endpoint=game-pg
if [[ "$action" == pg_chaos ]]; then
  compose_files+=(-f "$here/pg_chaos/compose.yml")
  game_pg_endpoint=game-pg-network
fi
compose_command=(docker compose --project-name "$COMPOSE_PROJECT_NAME" "${compose_files[@]}")
compose() { "${compose_command[@]}" "$@"; }
fixture() {
  local step=$1
  shift
  python3 "$here/compose_fixture.py" "$step" "$FULL_STACK_WORK" "$@"
}
setup_observe() {
  [[ "${FULL_STACK_CAPACITY_SETUP_RECEIPT:-0}" == 1 ]] || return 0
  case "$1" in
    entered|images|edge_dependencies|portal_start|portal_login_wait|gateway_health_wait|game_start|game_assignment_wait|game_readiness_wait|game_bundle_wait|fixture_provision|ready|portal_login_timeout|gateway_health_timeout|game_assignment_timeout|game_readiness_timeout|game_bundle_timeout) ;;
    *) return 0 ;;
  esac
  printf '%s %s\n' "$1" "$SECONDS" >&9 || :
}
fail() {
  case "$1" in
    'Portal login never became ready') setup_observe portal_login_timeout ;;
    'Gateway never became ready') setup_observe gateway_health_timeout ;;
    'Game did not register for assignment') setup_observe game_assignment_timeout ;;
    'Game never published ready=true') setup_observe game_readiness_timeout ;;
    'Capacity epoch world bundle did not match the pinned digest') setup_observe game_bundle_timeout ;;
  esac
  printf 'Full-stack Compose: %s\n' "$*" >&2
  return 1
}

# shellcheck source=game_node.sh
source "$here/game_node.sh"

project_resources() {
  local resource=$1
  shift
  local -a selectors=(--filter "label=com.docker.compose.project=$COMPOSE_PROJECT_NAME")
  case "$resource" in
    container) selectors+=(--all --no-trunc) ;;
    network) selectors+=(--no-trunc) ;;
  esac
  docker "$resource" ls --quiet "${selectors[@]}" "$@"
}

check_project() {
  local resource found owned id
  for resource in container network volume; do
    found="$(project_resources "$resource")" || return 1
    owned=""
    if [[ -n "${FULL_STACK_RUN_NONCE:-}" ]]; then
      owned="$(project_resources "$resource" --filter "label=com.oteryn.fullstack.run=$FULL_STACK_RUN_NONCE")" || return 1
    fi
    while IFS= read -r id; do
      if [[ -n "$id" ]] && ! grep -Fxq -- "$id" <<<"$owned"; then
        fail "Compose project name is already in use ($resource)"
        return 1
      fi
    done <<<"$found"
  done
}

load_run_nonce() {
  local nonce_file="$FULL_STACK_WORK/run-nonce"
  [[ -O "$FULL_STACK_WORK" && ! -L "$FULL_STACK_WORK" && -f "$nonce_file" && -O "$nonce_file" && ! -L "$nonce_file" ]] \
    || { fail 'No owned run nonce for this project'; return 1; }
  FULL_STACK_RUN_NONCE="$(<"$nonce_file")"
  [[ "$FULL_STACK_RUN_NONCE" =~ ^[0-9a-f]{32}$ ]] || { fail 'Invalid run nonce'; return 1; }
  export FULL_STACK_RUN_NONCE
}

remove_run_images() {
  local kind image owner failed=0
  for kind in game portal chaos; do
    image="$COMPOSE_PROJECT_NAME-$kind:$FULL_STACK_RUN_NONCE"
    owner="$(docker image inspect -f '{{index .Config.Labels "com.oteryn.fullstack.run"}}' "$image" 2>/dev/null)" || continue
    if [[ "$owner" == "$FULL_STACK_RUN_NONCE" ]]; then
      docker image rm --no-prune "$image" || failed=1
    fi
  done
  return "$failed"
}

down() {
  local resource ids failed=0
  local -a found
  local label="com.oteryn.fullstack.run=$FULL_STACK_RUN_NONCE"
  # Compose down selects by project name. Use exact IDs from both labels instead.
  for resource in container network volume; do
    ids="$(project_resources "$resource" --filter "label=$label")" || return 1
    if [[ -n "$ids" ]]; then
      mapfile -t found <<<"$ids"
      if [[ "$resource" == container ]]; then
        docker container rm -f "${found[@]}" || failed=1
      else
        docker "$resource" rm "${found[@]}" || failed=1
      fi
    fi
    ids="$(project_resources "$resource" --filter "label=$label")" || return 1
    if [[ -n "$ids" ]]; then
      printf 'Full-stack Compose left %s resources for this run\n' "$resource" >&2
      failed=1
    fi
  done
  remove_run_images || failed=1
  (( failed == 0 )) || return 1
  rm -rf -- "$FULL_STACK_WORK"
}

diagnostics() {
  local target="${FULL_STACK_ARTIFACTS:-}" log containers id
  [[ -n "$target" ]] || target="$(mktemp -d -t full-stack-failure.XXXXXXXX)" || return
  mkdir -p -- "$target" || return
  if [[ -n "${FULL_STACK_RUN_NONCE:-}" ]]; then
    containers="$(project_resources container --filter "label=com.oteryn.fullstack.run=$FULL_STACK_RUN_NONCE")"
    while IFS= read -r id; do
      [[ -z "$id" ]] || docker logs "$id"
    done <<<"$containers" >"$FULL_STACK_WORK/compose.log" 2>&1
  fi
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
  if (( status != 0 )) && [[ -n "${FULL_STACK_RUN_NONCE:-}" && -d "$FULL_STACK_WORK" ]]; then
    diagnostics
  fi
  # A successful explicit up hands ownership to the following test/down.
  if [[ -n "${FULL_STACK_RUN_NONCE:-}" ]] && (( status != 0 || keep == 0 )); then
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

select_revisions() {
  PLATFORM_SOURCE="$(cd "${PLATFORM_SOURCE:?Set PLATFORM_SOURCE to the Platform checkout}" && pwd)"
  game_sha="${GAME_SOURCE_SHA:-$(git -C "$GAME_SOURCE" rev-parse HEAD)}"
  platform_sha="$(git -C "$PLATFORM_SOURCE" rev-parse HEAD)"
  [[ "$game_sha" =~ ^[0-9a-f]{40}$ && "$platform_sha" =~ ^[0-9a-f]{40}$ ]] || fail 'Invalid source revision'
  [[ "${GAME_PLATFORM_REF:-$platform_sha}" == "$platform_sha" ]] || fail 'Platform checkout does not match the requested SHA'
}

select_images() {
  if [[ "$action" != build && "${FULL_STACK_IMAGES:-}" == ghcr ]]; then
    export FULL_STACK_GAME_IMAGE="${FULL_STACK_GAME_IMAGE:-ghcr.io/oteryn/oteryn-full-stack-game:latest}"
    export FULL_STACK_PORTAL_IMAGE="${FULL_STACK_PORTAL_IMAGE:-ghcr.io/oteryn/oteryn-full-stack-portal:latest}"
  elif [[ "$action" == build || "${FULL_STACK_PREBUILT:-0}" == 1 ]]; then
    export FULL_STACK_GAME_IMAGE="oteryn-full-stack-game:$game_sha"
    export FULL_STACK_PORTAL_IMAGE="oteryn-full-stack-portal:$platform_sha"
  else
    export FULL_STACK_GAME_IMAGE="$COMPOSE_PROJECT_NAME-game:$FULL_STACK_RUN_NONCE"
    export FULL_STACK_PORTAL_IMAGE="$COMPOSE_PROJECT_NAME-portal:$FULL_STACK_RUN_NONCE"
  fi
  # The runner already builds, loads, or checks the pulled runtime images.
  export FULL_STACK_RUNTIME_PULL_POLICY=never
  export FULL_STACK_CHAOS_IMAGE="$COMPOSE_PROJECT_NAME-chaos:${FULL_STACK_RUN_NONCE:-unassigned}"
}

clean_checkout() {
  local actual status
  # A sparse checkout omits workspace members (for example crates/admin/agent)
  # yet reports a clean status; only the committed archive is complete.
  [[ "$(git -C "$1" config --bool core.sparseCheckout 2>/dev/null)" != true ]] || return 1
  actual="$(git -C "$1" rev-parse HEAD)" || return 1
  # Docker would also copy ignored files (for example a local target directory).
  status="$(git -C "$1" status --porcelain --untracked-files=normal --ignored=matching)" || return 1
  [[ "$actual" == "$2" && -z "$status" ]]
}

build_images() {
  local platform_context="$PLATFORM_SOURCE" context="$FULL_STACK_WORK/build"
  local -a owner=()
  if [[ -n "${FULL_STACK_RUN_NONCE:-}" ]]; then
    owner=(--label "com.oteryn.fullstack.run=$FULL_STACK_RUN_NONCE")
  fi
  printf 'Building Game %s and Platform %s production runtimes\n' "$game_sha" "$platform_sha"
  if clean_checkout "$GAME_SOURCE" "$game_sha"; then
    docker build "${owner[@]}" --target runtime --build-arg "GAME_SOURCE_SHA=$game_sha" \
      -t "$FULL_STACK_GAME_IMAGE" -f "$GAME_SOURCE/deploy/oracle/game.Dockerfile" "$GAME_SOURCE"
  else
    # BuildKit consumes the committed tar directly. There is no second checkout.
    git -C "$GAME_SOURCE" archive "$game_sha" | docker build "${owner[@]}" --target runtime \
      --build-arg "GAME_SOURCE_SHA=$game_sha" -t "$FULL_STACK_GAME_IMAGE" -f deploy/oracle/game.Dockerfile -
  fi
  if ! clean_checkout "$PLATFORM_SOURCE" "$platform_sha"; then
    platform_context="$context/platform"
    mkdir -p "$platform_context"
    # The script's umask 077 would strip the archive's read bits, and COPY keeps
    # them, so the image's non-root portal could not read its static files.
    git -C "$PLATFORM_SOURCE" archive "$platform_sha" portal-rs deploy/oracle/staging.Dockerfile |
      (umask 022 && tar -x -C "$platform_context")
  fi
  docker build "${owner[@]}" --label "org.opencontainers.image.revision=$platform_sha" \
    --target runtime --build-arg "OTERYN_BUILD_COMMIT=$platform_sha" \
    -t "$FULL_STACK_PORTAL_IMAGE" -f "$platform_context/deploy/oracle/staging.Dockerfile" "$platform_context/portal-rs"
  rm -rf -- "$context"
}

prepare_images() {
  select_revisions
  select_images
  if [[ "${FULL_STACK_IMAGES:-}" == ghcr ]]; then
    docker pull -- "$FULL_STACK_GAME_IMAGE"
    docker pull -- "$FULL_STACK_PORTAL_IMAGE"
  fi
  if [[ "${FULL_STACK_IMAGES:-}" == ghcr || "${FULL_STACK_PREBUILT:-0}" == 1 ]]; then
    [[ "$(docker image inspect -f '{{index .Config.Labels "org.opencontainers.image.revision"}}' "$FULL_STACK_GAME_IMAGE")" == "$game_sha" ]] \
      || fail 'Missing prebuilt Game image at the requested revision'
    [[ "$(docker image inspect -f '{{index .Config.Labels "org.opencontainers.image.revision"}}' "$FULL_STACK_PORTAL_IMAGE")" == "$platform_sha" ]] \
      || fail 'Missing prebuilt Platform image at the requested revision'
  else
    build_images >"$FULL_STACK_WORK/build-images.log" 2>&1
  fi
  mkdir "$FULL_STACK_WORK/platform-e2e"
  git -C "$PLATFORM_SOURCE" archive "$platform_sha:portal-rs/e2e" | tar -x -C "$FULL_STACK_WORK/platform-e2e"
  npm --prefix "$FULL_STACK_WORK/platform-e2e" ci --ignore-scripts --no-audit --no-fund \
    >"$FULL_STACK_WORK/npm.log" 2>&1
}

write_compose_environment() {
  local name
  # Only the non-secret Compose inputs needed for a manual update.
  for name in COMPOSE_PROJECT_NAME FULL_STACK_WORK FULL_STACK_RUN_NONCE FULL_STACK_UID FULL_STACK_GID \
    FULL_STACK_PG_IMAGE FULL_STACK_PORTAL_DB FULL_STACK_NPC_SHA FULL_STACK_GAME_IMAGE FULL_STACK_PORTAL_IMAGE \
    FULL_STACK_HTTPS_PORT FULL_STACK_GAME_PORT FULL_STACK_INTERNAL_PORT FULL_STACK_GATEWAY_PORT; do
    if [[ -v "$name" ]]; then
      printf 'export %s=%q\n' "$name" "${!name}"
    fi
  done >"$FULL_STACK_WORK/compose.env.sh"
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
  fixture check-route "${compose_command[@]}"

  # Publish listeners only after the generated custody paths have been appended
  # to the environment. The dynamic mappings are assigned when the service starts.
  fixture report "$FULL_STACK_PORTAL_DB" 0 0
  compose up -d --no-deps portal gateway worker
  internal_port="$(published portal 18543)"
  gateway_port="$(published portal 18090)"
  [[ -n "$internal_port" && -n "$gateway_port" ]] || fail 'Missing published Portal or Gateway port'
  fixture endpoints "$internal_port" "$gateway_port"
  setup_observe portal_login_wait
  wait_http "$origin/en/login" || fail 'Portal login never became ready'
  setup_observe gateway_health_wait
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
  setup_observe entered
  check_project
  mkdir -m 0700 -- "$FULL_STACK_WORK"
  FULL_STACK_RUN_NONCE="$(openssl rand -hex 16)"
  export FULL_STACK_RUN_NONCE
  printf '%s\n' "$FULL_STACK_RUN_NONCE" >"$FULL_STACK_WORK/run-nonce"
  # The daemon reserves this exact name even when two runners use different state directories.
  docker create --name "$COMPOSE_PROJECT_NAME-fullstack-lock" --tmpfs /var/lib/postgresql \
    --label "com.docker.compose.project=$COMPOSE_PROJECT_NAME" \
    --label "com.oteryn.fullstack.run=$FULL_STACK_RUN_NONCE" "$FULL_STACK_PG_IMAGE" true >/dev/null
  setup_observe images
  prepare_images
  check_project
  fixture certificates
  setup_observe edge_dependencies
  compose up -d --wait platform-pg game-pg edge
  setup_observe portal_start
  portal_start >"$FULL_STACK_WORK/portal-setup.log" 2>&1
  setup_observe game_start
  game_node_start >"$FULL_STACK_WORK/game-setup.log" 2>&1
  if [[ -n "${FULL_STACK_CAPACITY_ACCOUNTS:-}" ]]; then
    [[ "$COMPOSE_PROJECT_NAME" == ofs-capacity-* ]] \
      && [[ "${FULL_STACK_IMAGES:-}" == ghcr || "${FULL_STACK_PREBUILT:-0}" == 1 ]] \
      || fail 'Capacity provisioning requires an isolated prebuilt project'
    setup_observe fixture_provision
    # Provisioner deliberately accepts only the base Compose argv. No service it
    # invokes uses the disposable Game serve-only diagnostic overlay.
    python3 "$here/capacity_fixtures.py" --work "$FULL_STACK_WORK" \
      --world-id "$WORLD_ID" --count "$FULL_STACK_CAPACITY_ACCOUNTS" --workers 1 \
      -- "${canonical_fixture_compose[@]}"
  fi
  if [[ "${FULL_STACK_IMAGES:-}" == ghcr ]]; then
    write_compose_environment
  fi
  touch "$FULL_STACK_WORK/ready"
  setup_observe ready
  printf 'Full-stack Compose project %s is ready\n' "$COMPOSE_PROJECT_NAME"
}

run_tests() {
  if [[ -f "$FULL_STACK_WORK/ready" ]]; then
    load_run_nonce
    check_project
    select_revisions
    select_images
  else
    up
  fi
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
# Never inherit an ownership token from the calling environment.
unset FULL_STACK_RUN_NONCE
if [[ "$action" == build ]]; then
  FULL_STACK_WORK="$(mktemp -d -t oteryn-full-stack-build.XXXXXXXX)"
  trap 'rm -rf -- "$FULL_STACK_WORK"' EXIT
  select_revisions
  select_images
  build_images
  exit
fi
if [[ "$action" == down ]]; then
  [[ -e "$FULL_STACK_WORK" ]] || exit 0
  load_run_nonce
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
