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

game_node_start() {
  local config="$FULL_STACK_WORK/config"
  local control_password runtime_password node revision identity
  control_password="$(<"$config/game-control-password")"
  runtime_password="$(<"$config/game-runtime-password")"
  fixture game "$(service_ip portal)" "$(service_ip game-pg)" "$GAME_SOURCE/content/world/pins/oteryn.json"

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
    install -m 0644 /fixture/ca.pem "$ops/db-ca.pem"
    install -m 0644 /fixture/ca.pem "$ops/platform-ca.pem"
    install -m 0600 /fixture/scope-assignment.key "$ops/scope-assignment.key"
    for role in runtime-status lcfa bootstrap-intents scope-assignment; do
      install -m 0644 "/fixture/$role.pem" "$ops/$role.crt"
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

  game_bootstrap "$ACCOUNT_ID" 01934f10-7c04-7001-805b-3b1122334401 'Qualification One'
  printf '%s\n' 'Qualification One' >"$FULL_STACK_WORK/character-name"
  if [[ -n "${FULL_STACK_CLIENT_BINARY:-}" ]]; then
    game_bootstrap "$SECOND_ACCOUNT_ID" 01934f10-7c04-7002-805b-3b1122334402 'Qualification Two'
  fi
}

game_bootstrap() {
  local account=$1 operation=$2 name=$3 args
  args="$(python3 - "$account" "$WORLD_ID" "$operation" "$name" <<'PY'
import json
import sys
account, world, operation, name = sys.argv[1:]
print(json.dumps(dict(accountId=account, targetWorldId=world, operationId=operation,
    profileRevision="nb-profile-1", rulesetRevision="nb-ruleset-1",
    contentRevision="s3b-content-1", starterTemplateRevision="newhaven-starter-r1",
    requestedName=name, requestedSex="Female", requestedVocation="Knight")))
PY
)"
  compose exec -T portal /app/oteryn-portal seed bootstrap-intent "$args"
  game_ops character bootstrap --socket /qualification/state/run/control.sock --operation-id "$operation"
}
