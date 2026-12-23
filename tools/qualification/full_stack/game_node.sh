#!/usr/bin/env bash
# Game's shipping operator uses UID 0 inside its one-shot container. The node
# retains the production image's distinct UID and database runtime role.
game_psql() {
  compose exec -T game-pg psql -X -v ON_ERROR_STOP=1 -qAt -U game_admin -d oteryn_node_boot "$@"
}

game_ops() {
  compose run --rm --no-deps -T game-ops "$@"
}

game_condition() {
  local pattern=$1 deadline=$((SECONDS + 120))
  until compose logs --no-color --no-log-prefix game >"$FULL_STACK_WORK/node.log" &&
    grep -Eq "$pattern" "$FULL_STACK_WORK/node.log"; do
    (( SECONDS < deadline )) || return 1
    [[ -n "$(compose ps --status running -q game)" ]] || return 1
    sleep 0.5
  done
}

capacity_initialize_world_epoch() {
  local count=${FULL_STACK_CAPACITY_ACCOUNTS:-}
  [[ -n "$count" ]] || return 0
  [[ "$count" =~ ^[1-9][0-9]{0,2}$ ]] && (( count <= 256 )) ||
    { fail 'Invalid capacity epoch cohort'; return 1; }
  [[ "$COMPOSE_PROJECT_NAME" == ofs-capacity-* && "$action" != pg_chaos ]] &&
    [[ "${FULL_STACK_IMAGES:-}" == ghcr || "${FULL_STACK_PREBUILT:-0}" == 1 ]] &&
    [[ "${FULL_STACK_RUN_NONCE:-}" =~ ^[0-9a-f]{32}$ ]] ||
    { fail 'Capacity epoch requires an owned disposable prebuilt project'; return 1; }
  check_project || return 1
  local owner_format='{{index .Config.Labels "com.docker.compose.project"}}|{{index .Config.Labels "com.oteryn.fullstack.run"}}'
  local service_format="$owner_format"'|{{index .Config.Labels "com.docker.compose.service"}}|{{.State.Running}}'
  local expected="$COMPOSE_PROJECT_NAME|$FULL_STACK_RUN_NONCE" service id
  [[ "$(docker inspect --type container --format "$owner_format" "$COMPOSE_PROJECT_NAME-fullstack-lock")" == "$expected" ]] ||
    { fail 'Capacity epoch lock ownership mismatch'; return 1; }
  for service in game game-pg; do
    id="$(compose ps --status running -q "$service")" || return 1
    [[ "$id" =~ ^[0-9a-f]{12,64}$ &&
       "$(docker inspect --type container --format "$service_format" "$id")" == "$expected|$service|true" ]] ||
      { fail 'Capacity epoch service ownership mismatch'; return 1; }
  done

  local digest result verified
  digest="$(python3 - "$GAME_SOURCE/content/world/pins/oteryn.json" <<'PY_WORLD_PIN'
import json
from pathlib import Path
import re
import sys
pin = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
digest = pin.get("digest")
if (pin.get("schema") != "OTERYN_WORLD_PIN/v2" or pin.get("production") is not False
        or not isinstance(digest, str) or not re.fullmatch(r"[a-f0-9]{64}", digest)):
    raise SystemExit("invalid disposable World pin")
print(digest)
PY_WORLD_PIN
  )" || return 1
  game_condition "event=world_bundle .*state=booted map_revision=sha256:$digest([[:space:]]|$)|event=world_bundle state=booted map_revision=sha256:$digest([[:space:]]|$)" ||
    { fail 'Capacity epoch world bundle did not match the pinned digest'; return 1; }

  result="$({
    printf '%s\n' 'PREPARE capacity_world_epoch(UUID, UUID, TEXT, TEXT) AS'
    cat "$GAME_SOURCE/tools/qualification/node_boot/world_epoch.sql" || exit 1
    printf '%s\n' "EXECUTE capacity_world_epoch(:'world', :'channel', :'digest', :'digest');" \
                   "EXECUTE capacity_world_epoch(:'world', :'channel', :'digest', :'digest');"
  } | game_psql -v world="$WORLD_ID" -v channel="$CHANNEL_ID" -v digest="$digest")" || return 1
  [[ "$result" == $'t\nf' || "$result" == $'f\nf' ]] ||
    { fail 'Capacity epoch initialization or idempotent replay failed'; return 1; }

  verified="$(game_psql -v world="$WORLD_ID" -v digest="$digest" <<'SQL_WORLD_EPOCH'
BEGIN READ ONLY;
SELECT (a.reset_epoch = 0 AND e.target_digest = decode(:'digest', 'hex')
        AND e.map_revision = 'sha256:' || :'digest'
        AND e.calendar = 'TIBIA_SERVER_SAVE_BERLIN_06' AND e.calendar_revision = 1
        AND NOT EXISTS (SELECT 1 FROM game_world_reset_jobs j
                        WHERE j.world_id = a.world_id AND j.phase = 'RETIRING'))
FROM game_world_reset_active a JOIN game_world_reset_epochs e USING (world_id, reset_epoch)
WHERE a.world_id = :'world'::uuid;
COMMIT;
SQL_WORLD_EPOCH
  )" || return 1
  [[ "$verified" == t ]] || { fail 'Capacity epoch readback mismatch'; return 1; }
  printf '%s\n' 'capacity_world_epoch_ready epoch=0 replay=idempotent'
}

game_node_start() {
  local config="$FULL_STACK_WORK/config"
  local control_password runtime_password node revision identity
  control_password="$(<"$config/game-control-password")"
  runtime_password="$(<"$config/game-runtime-password")"
  fixture game "$(service_ip portal)" "$(service_ip "$game_pg_endpoint")" "$GAME_SOURCE/content/world/pins/oteryn.json"

  compose run --rm --no-deps -T game-setup '
    set +x
    install -d -m 0755 /qualification/config/node /qualification/state/operator
    install -d -m 0700 /qualification/config/ops
    install -d -o 1001 -g 1001 -m 0700 /qualification/config/node/secrets \
      /qualification/state/run /qualification/state/character /qualification/state/audit
    install -m 0644 /fixture/node.toml /qualification/config/node.toml
    install -m 0600 /fixture/ops.toml /qualification/config/ops.toml
    install -m 0644 /fixture/assignment-report.toml /qualification/config/ops/assignment-report.toml
    ops=/qualification/config/ops
    secrets=/qualification/config/node/secrets
    install -m 0600 /fixture/game-control-password "$ops/pg-password"
    install -m 0600 /fixture/ca.pem "$ops/db-ca.pem"
    install -m 0600 /fixture/ca.pem "$ops/platform-ca.pem"
    install -m 0600 /fixture/scope-assignment.key "$ops/scope-assignment.key"
    for role in runtime-status lcfa bootstrap-intents scope-assignment; do
      install -m 0600 "/fixture/$role.pem" "$ops/$role.crt"
    done
    install -o 1001 -g 1001 -m 0600 /fixture/game-runtime-password "$secrets/pg-password"
    for ca in db-ca server-ca; do
      install -o 1001 -g 1001 -m 0600 /fixture/ca.pem "$secrets/$ca.pem"
    done
    mv "$secrets/server-ca.pem" "$secrets/server-ca.crt"
    install -o 1001 -g 1001 -m 0600 /fixture/localhost.pem /fixture/localhost.key "$secrets/"
    install -o 1001 -g 1001 -m 0600 /fixture/native-evidence.pem "$secrets/client.crt"
    install -o 1001 -g 1001 -m 0600 /fixture/native-evidence.key "$secrets/client.key"
    for role in runtime-status lcfa bootstrap-intents character-commands character-services; do
      install -o 1001 -g 1001 -m 0600 "/fixture/$role.pem" "$secrets/$role.crt"
      install -o 1001 -g 1001 -m 0600 "/fixture/$role.key" "$secrets/$role.key"
    done
    printf "0\n" > /qualification/state/run/lcfa-epoch-fence
    chown 1001:1001 /qualification/state/run/lcfa-epoch-fence
    chmod 0600 /qualification/state/run/lcfa-epoch-fence
    export OTERYN_GAME_MIGRATION_DATABASE_URL="$(cat /fixture/game-migration-url)"
    exec oteryn-game-migrate
  '
  [[ "$(game_psql -c 'SHOW server_version_num')" == 180006 && "$(game_psql -c 'SHOW ssl')" == on ]]
  game_psql <<SQL
CREATE ROLE fse_control LOGIN PASSWORD '$control_password' IN ROLE oteryn_game_control;
CREATE ROLE fse_runtime LOGIN PASSWORD '$runtime_password' IN ROLE oteryn_game_runtime;
GRANT CONNECT ON DATABASE oteryn_node_boot TO fse_control, fse_runtime;
INSERT INTO game_control_scope_grants SELECT 'fse_control', '$WORLD_ID', '$CHANNEL_ID', op FROM unnest(ARRAY[1,4]::smallint[]) op;
INSERT INTO game_control_field_policy_grants VALUES ('fse_control', '$WORLD_ID', 'policy-s3b-1');
SQL
  compose exec -T game-pg sh -ec '
    set +x
    export PGPASSWORD="$(cat /fixture/game-control-password)"
    exec psql -X -v ON_ERROR_STOP=1 -qAt -h 127.0.0.1 -U fse_control -d oteryn_node_boot "$@"
  ' sh -v world="$WORLD_ID" <<'SQL'
INSERT INTO game_spell_field_world_policies (world_id, world_policy_revision, world_type, protection_level, in_fight_ms, source_pin, control_role, decision_identity)
VALUES (:'world', 'policy-s3b-1', 1, 8, 60000, '99902524e052f37574194466c2949c576e4ab269', session_user, 'full-stack-e2e');
SQL

  local -a revisions=(nb-profile-1 nb-ruleset-1 s3b-content-1 newhaven-starter-r1)
  game_ops authorization issue --file launch.json --binding full-stack-e2e
  game_ops s2 issue --node-config /qualification/config/node.toml --file s2.json \
    --namespace full-stack-e2e --authorization disposable-qualification
  game_ops character fresh-store --request fresh-store.json
  game_ops character interpretation --profile "${revisions[0]}" --ruleset "${revisions[1]}" \
    --content "${revisions[2]}" --starter "${revisions[3]}"
  compose up -d --no-deps game
  game_condition 'event=awaiting_assignment ' || fail 'Game did not register for assignment'
  node="$(sed -n 's/.*awaiting_assignment.*node_id=\([^ "]*\).*/\1/p' "$FULL_STACK_WORK/node.log" | tail -n 1)"
  revision="$(sed -n 's/.*awaiting_assignment.*registration_revision=\([^ "]*\).*/\1/p' "$FULL_STACK_WORK/node.log" | tail -n 1)"
  identity="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["clients"]["runtime-status"]["san"])' "$FULL_STACK_WORK/portal-report.json")"
  game_ops content activate --request content.json --world "$WORLD_ID" --channel "$CHANNEL_ID" --sequence 1 --previous empty
  game_ops assignment assign --request assignment.json --world "$WORLD_ID" --channel "$CHANNEL_ID" --node-id "$node" \
    --revision "$revision" --report-config /qualification/config/ops/assignment-report.toml \
    --node-config /qualification/config/node.toml --node-identity "$identity"
  game_condition 'event=readiness .*ready=true' || fail 'Game never published ready=true'

  capacity_initialize_world_epoch || return 1

  game_bootstrap "$ACCOUNT_ID" 01934f10-7c04-7001-805b-3b1122334401 'Qualification One'
  printf '%s\n' 'Qualification One' >"$FULL_STACK_WORK/character-name"
  if [[ "$action" != pg_chaos && -n "${FULL_STACK_CLIENT_BINARY:-}" ]]; then
    game_bootstrap "$SECOND_ACCOUNT_ID" 01934f10-7c04-7002-805b-3b1122334402 'Qualification Two'
  fi
}

game_bootstrap() {
  local account=$1 operation=$2 name=$3 args
  args="$(fixture bootstrap "$account" "$WORLD_ID" "$operation" "$name")"
  compose exec -T portal /app/oteryn-portal seed bootstrap-intent "$args" | fixture check-bootstrap "$args"
  game_ops character bootstrap --socket /qualification/state/run/control.sock --operation-id "$operation"
}
