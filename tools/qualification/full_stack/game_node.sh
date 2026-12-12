#!/usr/bin/env bash
# Minimal offline-character node. Reuse Platform composition and the ordinary
# Game migration, operator and server entry points used by node boot.
game_pg_container=''
game_node_pid=''
game_node_user=''
game_base=''

game_node_cleanup() {
  if [[ -n "$game_node_pid" ]]; then
    kill -TERM "$game_node_pid" 2>/dev/null || true
    local deadline=$((SECONDS + 15))
    while kill -0 "$game_node_pid" 2>/dev/null && (( SECONDS < deadline )); do sleep 0.2; done
  fi
  if [[ -n "$game_node_user" ]]; then
    sudo pkill -KILL -u "$game_node_user" 2>/dev/null || true
    [[ -z "$game_node_pid" ]] || wait "$game_node_pid" 2>/dev/null || true
    sudo userdel "$game_node_user" || true
  fi
  if [[ -n "$game_pg_container" ]]; then
    docker rm --force --volumes "$game_pg_container" >/dev/null 2>&1 || true
  fi
  if [[ -n "$game_base" ]]; then
    sudo rm -rf -- "$game_base"
  fi
}

game_psql() {
  docker exec -i "$game_pg_container" psql -X -v ON_ERROR_STOP=1 -qAt -U game_admin -d oteryn_node_boot "$@"
}

game_ops() {
  sudo env OTERYN_CHARACTER_COMMANDS_V2_ENABLED=true "$game_base/bin/oteryn-game-ops" \
    --config "$game_base/ops/ops.toml" "$@"
}

# The operator and node emit the same ordered fields as the scoped SQL readback.
game_activation_tuple() {
  sed -nE "s/.*${1}activation_sequence=([0-9]+) server_digest=([0-9a-f]{64}) client_digest=([0-9a-f]{64}) frame_binding=([0-9a-f]{64})(\"|[[:space:]].*|$)/\\1|\\2|\\3|\\4/p" "$2"
}

game_activation_readback() {
  local phase="$1" expected="$2" result database tuple
  result="$(game_psql -v world="$WORLD_ID" -v channel="$CHANNEL_ID" <<'SQL'
SELECT current_database(), current_user, coalesce(inet_server_addr()::text, 'local_socket'),
       coalesce(inet_server_port(), current_setting('port')::int), system_identifier
FROM pg_control_system();
SELECT activation_sequence, encode(server_artifact_digest, 'hex'),
       encode(client_artifact_digest, 'hex'), encode(frame_binding_digest, 'hex')
FROM public.game_content_activations
WHERE world_id = :'world'::uuid AND channel_id = :'channel'::uuid
ORDER BY activation_sequence DESC LIMIT 1;
SQL
  )" || game_platform_fail game content_activation_readback_failed
  database="${result%%$'\n'*}"
  tuple=''
  if [[ "$result" == *$'\n'* ]]; then
    tuple="${result#*$'\n'}"
  fi
  evidence "flow=content_activation_readback phase=$phase world=$WORLD_ID channel=$CHANNEL_ID database=$database activation=${tuple:-missing}"
  [[ -n "$tuple" && "$tuple" == "$expected" ]] \
    || game_platform_fail game "content_activation_${phase}_mismatch"
  printf '%s\n' "$result" >"$WORK/content-activation-$phase.log"
}

game_node_await() {
  local pattern="$1" deadline=$((SECONDS + $2))
  until grep -Eq "$pattern" "$WORK/node.log"; do
    kill -0 "$game_node_pid" 2>/dev/null && (( SECONDS < deadline )) \
      || game_platform_fail game "$3"
    sleep 0.2
  done
}

game_node_start() {
  [[ "${FULL_STACK_E2E:-}" == 1 && "${FULL_STACK_STORE:-}" == 0 ]] || return 2
  [[ -n "${FULL_STACK_GAME_PREBUILT_DIR:-}" ]] || game_platform_fail preflight missing_game_prebuilt
  python3 "$GAME_SOURCE/tools/qualification/node_boot/prebuilt.py" verify default "$FULL_STACK_GAME_PREBUILT_DIR" \
    || game_platform_fail preflight invalid_game_prebuilt
  command -v sudo >/dev/null && sudo -n true || game_platform_fail preflight missing_game_operator
  local admin_password control_password runtime_password service_user
  admin_password="$(openssl rand -hex 32)"
  control_password="$(openssl rand -hex 32)"
  runtime_password="$(openssl rand -hex 32)"
  service_user="fse2e-$(openssl rand -hex 6)"
  sudo useradd --system --no-create-home --shell /usr/sbin/nologin "$service_user"
  game_node_user="$service_user"
  local SERVICE_UID
  SERVICE_UID="$(id -u "$game_node_user")"
  # The production operator checks ownership of every ancestor of its state.
  game_base="$(sudo mktemp -d -t full-stack-game.XXXXXXXX)"
  local BASE="$game_base"
  local NODE_BOOT_UNPRIVILEGED=0
  sudo install -d -m 0755 "$BASE" "$BASE/bin" "$BASE/node" "$BASE/state"
  sudo install -d -m 0700 "$BASE/ops"
  sudo install -d -o "$SERVICE_UID" -m 0700 "$BASE/run" "$BASE/node/secrets" "$BASE/character" "$BASE/audit"
  sudo install -m 0755 "$FULL_STACK_GAME_PREBUILT_DIR/default/"oteryn-game-{server,ops,migrate} "$BASE/bin/"

  game_pg_container="$WP5_PROJECT-game-postgres"
  docker run --detach --name "$game_pg_container" --publish "127.0.0.1:$PG_PORT:5432" \
    --env POSTGRES_USER=game_admin --env POSTGRES_PASSWORD="$admin_password" --env POSTGRES_DB=oteryn_node_boot \
    --volume "$WORK/localhost.pem:/tls/server.crt:ro" --volume "$WORK/localhost.key:/tls/server.key:ro" \
    --entrypoint bash "$PG_IMAGE" -c \
    'install -o postgres -m 0600 /tls/server.key /tmp/server.key && install -o postgres -m 0644 /tls/server.crt /tmp/server.crt && exec docker-entrypoint.sh postgres -c ssl=on -c ssl_cert_file=/tmp/server.crt -c ssl_key_file=/tmp/server.key' >/dev/null
  local deadline=$((SECONDS + 60))
  until docker exec "$game_pg_container" pg_isready -h 127.0.0.1 -U game_admin >/dev/null 2>&1; do
    (( SECONDS < deadline )) || game_platform_fail game postgres_not_ready
    sleep 0.2
  done
  [[ "$(game_psql -c 'SHOW server_version_num')" == 180006 && "$(game_psql -c 'SHOW ssl')" == on ]] \
    || game_platform_fail game invalid_postgres_configuration
  OTERYN_GAME_MIGRATION_DATABASE_URL="postgresql://game_admin:$admin_password@127.0.0.1:$PG_PORT/oteryn_node_boot" \
    "$BASE/bin/oteryn-game-migrate"
  game_psql <<SQL
CREATE ROLE fse_control LOGIN PASSWORD '$control_password' IN ROLE oteryn_game_control;
CREATE ROLE fse_runtime LOGIN PASSWORD '$runtime_password' IN ROLE oteryn_game_runtime;
GRANT CONNECT ON DATABASE oteryn_node_boot TO fse_control, fse_runtime;
INSERT INTO game_control_scope_grants SELECT 'fse_control', '$WORLD_ID', '$CHANNEL_ID', op FROM unnest(ARRAY[1,4]::smallint[]) op;
INSERT INTO game_control_field_policy_grants VALUES ('fse_control', '$WORLD_ID', 'policy-s3b-1');
SQL
  docker exec -i -e PGPASSWORD="$control_password" "$game_pg_container" \
    psql -X -v ON_ERROR_STOP=1 -qAt -h 127.0.0.1 -U fse_control -d oteryn_node_boot <<SQL
INSERT INTO game_spell_field_world_policies (world_id, world_policy_revision, world_type, protection_level, in_fight_ms, source_pin, control_role, decision_identity)
VALUES ('$WORLD_ID', 'policy-s3b-1', 1, 8, 60000, '99902524e052f37574194466c2949c576e4ab269', session_user, 'full-stack-e2e');
SQL

  printf '%s\n' "$control_password" >"$WORK/game-control-password"
  printf '%s\n' "$runtime_password" >"$WORK/game-runtime-password"
  sudo install -m 0600 "$WORK/game-control-password" "$BASE/ops/pg-password"
  sudo install -o "$SERVICE_UID" -m 0600 "$WORK/game-runtime-password" "$BASE/node/secrets/pg-password"
  sudo install -m 0600 "$WORK/ca.pem" "$BASE/ops/db-ca.pem"
  sudo install -o "$SERVICE_UID" -m 0600 "$WORK/ca.pem" "$BASE/node/secrets/db-ca.pem"
  sudo install -o "$SERVICE_UID" -m 0600 "$WORK/localhost.pem" "$WORK/localhost.key" "$BASE/node/secrets/"
  sudo install -o "$SERVICE_UID" -m 0600 "$WP5_PKI/server-ca.crt" "$WP5_PKI/client.crt" "$WP5_PKI/client.key" "$BASE/node/secrets/"
  local name=Qualification\ One operation=01934f10-7c04-7001-805b-3b1122334401
  local -a interpretation=(nb-profile-1 nb-ruleset-1 s3b-content-1 newhaven-starter-r1)
  python3 "$here/node_config.py" base "$WORK" "$BASE" "$SERVICE_UID" "$PG_PORT" "${interpretation[2]}"
  game_platform_config "$WORK/node.toml"
  python3 "$here/node_config.py" services "$WORK" "$BASE" "$SERVICE_UID"
  sudo install -m 0644 "$WORK/node.toml" "$BASE/node/node.toml"
  sudo install -m 0600 "$WORK/ops.toml" "$BASE/ops/ops.toml"
  game_ops authorization issue --file launch.json --binding full-stack-e2e
  game_ops s2 issue --node-config "$BASE/node/node.toml" --file s2.json --namespace full-stack-e2e --authorization disposable-qualification
  game_ops character fresh-store --request fresh-store.json
  game_ops character interpretation --profile "${interpretation[0]}" --ruleset "${interpretation[1]}" \
    --content "${interpretation[2]}" --starter "${interpretation[3]}"

  sudo -u "$game_node_user" env OTERYN_CHARACTER_COMMANDS_V2_ENABLED=true \
    "$BASE/bin/oteryn-game-server" serve --config "$BASE/node/node.toml" >"$WORK/node.log" 2>&1 &
  game_node_pid=$!
  game_node_await 'event=awaiting_assignment ' 120 assignment_not_ready
  local node revision identity
  node="$(sed -n 's/.*awaiting_assignment.*node_id=\([^ "]*\).*/\1/p' "$WORK/node.log" | tail -n 1)"
  revision="$(sed -n 's/.*awaiting_assignment.*registration_revision=\([^ "]*\).*/\1/p' "$WORK/node.log" | tail -n 1)"
  identity="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["clients"]["runtime-status"]["san"])' "$WORK/portal-report.json")"
  game_ops content activate --request content.json --world "$WORLD_ID" --channel "$CHANNEL_ID" --sequence 1 --previous empty \
    2>&1 | tee "$WORK/content-activation-operator.log"
  local issued_tuple
  issued_tuple="$(game_activation_tuple 'content_activation=recorded ' "$WORK/content-activation-operator.log")"
  game_activation_readback issued "$issued_tuple"
  game_ops assignment assign --request assignment.json --world "$WORLD_ID" --channel "$CHANNEL_ID" --node-id "$node" \
    --revision "$revision" --report-config "$BASE/ops/assignment-report.toml" --node-config "$BASE/node/node.toml" --node-identity "$identity"
  game_node_await 'event=readiness .*ready=true' 120 node_not_ready
  game_activation_readback ready "$issued_tuple"
  cmp -s "$WORK/content-activation-issued.log" "$WORK/content-activation-ready.log" \
    || game_platform_fail game content_activation_database_changed
  grep -Eq "event=configuration_accepted .*detail=\"world_id=$WORLD_ID channel_id=$CHANNEL_ID\"$" "$WORK/node.log" \
    && [[ "$(game_activation_tuple 'event=content_activated .*detail="' "$WORK/node.log")" == "$issued_tuple" ]] \
    || game_platform_fail game content_activation_node_mismatch

  python3 "$GAME_SOURCE/tools/qualification/game_platform/composition.py" bootstrap \
    "$WORK" "$ACCOUNT_ID" "$WORLD_ID" "$operation" "${interpretation[@]}" "$name" Knight
  game_ops character bootstrap --socket "$BASE/run/control.sock" --operation-id "$operation"
  printf '%s\n' "$name" >"$WORK/character-name"
  evidence 'flow=character_bootstrap source=platform_intent postgres=18.6'
}
