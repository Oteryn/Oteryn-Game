#!/usr/bin/env bash
# Define the node lifecycle and gameplay qualification stages.

operator_setup() { # §4.1 operator setup before the node starts
  local starter="${INTERPRETATION[3]}"
  if [[ "$NODE_BOOT_D150_LEGACY" == 1 ]]; then
    starter=nb-starter-1
  fi
  ops authorization issue --file launch-a.json --binding node-boot-a
  write_node_config launch-a.json
  ops s2 issue --node-config "$BASE/node/node.toml" --file s2-fresh-store.json --namespace node-boot --authorization disposable-qualification
  if ops character interpretation --profile "${INTERPRETATION[0]}" --ruleset "${INTERPRETATION[1]}" --content "${INTERPRETATION[2]}" --starter "$starter"; then
    fail "interpretation configured before the fresh store"
  fi
  ops character fresh-store --request fresh-store.json
  ops character fresh-store --request fresh-store.json
  ops character interpretation --profile "${INTERPRETATION[0]}" --ruleset "${INTERPRETATION[1]}" --content "${INTERPRETATION[2]}" --starter "$starter"
  evidence "operator=authorization,s2_issuance,fresh_store,interpretation interpretation_before_store=refused fresh_store_rerun=idempotent"
}

configuration_negatives() { # exit before binding, no secret in output
  "${as_operator[@]}" cp "$BASE/node/node.toml" "$BASE/node/insecure.toml"; "${as_operator[@]}" chmod 0666 "$BASE/node/insecure.toml"
  "${as_operator[@]}" ln -sf "$BASE/node/node.toml" "$BASE/node/link.toml"
  "${as_operator[@]}" sed '/^map_revision/d' "$BASE/node/node.toml" | "${as_operator[@]}" tee "$BASE/node/missing.toml" >/dev/null
  "${as_operator[@]}" sed 's/^max_connections = 256/max_connections = 257/' "$BASE/node/node.toml" | "${as_operator[@]}" tee "$BASE/node/over.toml" >/dev/null
  "${as_operator[@]}" chmod 0644 "$BASE/node/missing.toml" "$BASE/node/over.toml"
  local config code failed=0
  for config in insecure link missing over; do
    set +e
    "${as_service[@]}" env "${NODE_GAMEPLAY_ENV[@]}" "$BASE/bin/oteryn-game-server" serve --config "$BASE/node/$config.toml" 2>> "$WORK/negative.log"
    code=$?
    set -e
    echo "configuration $config exit=$code"
    [[ $code == 10 ]] || failed=1
  done
  ! grep -q "$RUNTIME_PASSWORD" "$WORK/negative.log" || { echo "secret in output"; failed=1; }
  [[ $failed == 0 ]]
  evidence "configuration group_writable=exit10 symlink=exit10 missing_key=exit10 over_maximum=exit10 secrets_in_output=0"
}

# Deployment administration: only the database owner writes these grant tables.
assignment_report_args() { # fills the caller's report_args on the Platform lifecycles
  if [[ "${NODE_BOOT_LIFECYCLE:-}" == game_platform || "${NODE_BOOT_LIFECYCLE:-}" == native_reference ]]; then
    report_args=(--report-config "$BASE/ops/assignment-report.toml" --node-config "$BASE/node/node.toml"
      --node-identity "$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["clients"]["runtime-status"]["san"])' "$WORK/portal-report.json")")
  fi
}
node_deployment_grants() {
  [[ "$(echo "SELECT current_user = pg_get_userbyid(datdba) FROM pg_database WHERE datname=current_database()" | psql_admin oteryn_node_boot)" == t ]] || fail "deployment issuer is not the database owner"
  local operations=1,2,3,4
  [[ "${NODE_BOOT_LIFECYCLE:-}" != game_platform ]] || operations=1,4
  # The reference run also proves the superseding replacement (operation 2).
  [[ "${NODE_BOOT_LIFECYCLE:-}" != native_reference ]] || operations=1,2,4
  psql_admin oteryn_node_boot <<SQL
INSERT INTO game_control_scope_grants SELECT 'nb_control', '$WORLD_ID', '$CHANNEL_ID', op FROM unnest(ARRAY[$operations]::smallint[]) op;
INSERT INTO game_control_field_policy_grants VALUES ('nb_control', '$WORLD_ID', 'policy-s3b-1');
SQL
  # Match the readiness revision with explicit control-owned non-PvP facts.
  # Authenticate as the granted login: SET ROLE cannot satisfy the insert guard.
  docker exec -i -e PGPASSWORD="$CONTROL_PASSWORD" "$PG_CONTAINER" \
    psql -v ON_ERROR_STOP=1 -qAt -h 127.0.0.1 -U nb_control -d oteryn_node_boot <<SQL
INSERT INTO game_spell_field_world_policies (world_id, world_policy_revision, world_type, protection_level, in_fight_ms, source_pin, control_role, decision_identity)
VALUES ('$WORLD_ID', 'policy-s3b-1', 1, 8, 60000, '99902524e052f37574194466c2949c576e4ab269', session_user, 'node-boot-qualification');
SQL
  [[ "$(echo "SELECT has_table_privilege('nb_control','game_control_scope_grants','INSERT,UPDATE,DELETE,TRUNCATE') OR has_table_privilege('nb_runtime','game_control_scope_grants','INSERT,UPDATE,DELETE,TRUNCATE')" | psql_admin oteryn_node_boot)" == f ]] || fail "Game role can issue control-scope grants"
  [[ "$(echo "SELECT string_agg(operation::text, ',' ORDER BY operation) FROM game_control_scope_grants WHERE control_role='nb_control' AND world_id='$WORLD_ID' AND channel_id='$CHANNEL_ID'" | psql_admin oteryn_node_boot)" == "$operations" ]] || fail "deployment grant scope or operations mismatch"
  evidence "flow=deployment_administration issuer=database_owner scope=seeded_world_channel operations=$operations game_roles_can_issue=0"
}

node_assigned_ready() { # §4.2–§4.4
  local boot_started=$SECONDS
  start_node
  remember NODE_PID "$NODE_PID"
  await_log awaiting_assignment 120
  node_complete_assignment "$boot_started"
}

assign_soulpit_instance() {
  local instance=$1 node=$2 revision=$3
  psql_admin oteryn_node_boot <<SQL
INSERT INTO game_control_activity_scope_grants VALUES ('nb_control', '$WORLD_ID', '$instance', 1);
SQL
  ops assignment assign --request "assign-$instance.json" --world "$WORLD_ID" --instance "$instance" --node-id "$node" --revision "$revision"
}

assert_soulpit_instance_ready() {
  local instance=$1 node=$2 revision=$3 count
  count="$(psql_admin oteryn_node_boot <<SQL
SELECT count(*)
FROM game_runtime_scope_assignments a
JOIN game_durability_admission_runtime_guards g
  ON g.scope_key = decode('02','hex') || uuid_send(a.world_id) || uuid_send(a.activity_instance_id)
 AND g.ownership_generation = a.ownership_generation AND g.ready
WHERE a.world_id = '$WORLD_ID' AND a.activity_instance_id = '$instance'
  AND a.scope_kind = 3 AND a.state = 1
  AND a.holder_node_id = '$node' AND a.holder_registration_revision = '$revision'
  AND NOT EXISTS (
    SELECT 1 FROM game_activity_handoff_groups h
    WHERE h.world_id = a.world_id AND h.instance_id = a.activity_instance_id
  )
  AND NOT EXISTS (
    SELECT 1 FROM game_durability_reconnect_sessions s
    WHERE s.runtime_scope_world_id = a.world_id AND s.runtime_scope_instance_id = a.activity_instance_id
  );
SQL
)"
  [[ "$count" == 1 ]] || fail "Soulpit Instance not assigned and ready for this booted node"
}

retire_seasonal_raid() { # database world
  local retired
  retired="$({
    echo 'PREPARE node_boot_seasonal_raid(UUID) AS'
    cat "$GAME_SOURCE/tools/qualification/node_boot/seasonal_raid.sql"
    printf "EXECUTE node_boot_seasonal_raid('%s');\n" "$2"
  } | psql_admin "$1")"
  [[ "$retired" == true ]] || { fail "seasonal raid fixture"; return 1; }
  evidence "world=$2 source=qualification_fixture retired_raid=grynch_clan_goblin_invasion"
}

# Row A30 part 0 lets the node spawn one boss at a time, so every boss starts held back.
hold_bosses() { # database world channel
  {
    echo 'PREPARE node_boot_hold_bosses(UUID, UUID) AS'
    cat "$GAME_SOURCE/tools/qualification/cue_audit/a30_hold.sql"
    printf "EXECUTE node_boot_hold_bosses('%s', '%s');\n" "$2" "$3"
  } | psql_admin "$1" >/dev/null || { fail "boss hold fixture"; return 1; }
  evidence "world=$2 source=qualification_fixture held_bosses=a30"
}

# Shared continuation: the lane keeps this node alive during ungranted proofs.
node_complete_assignment() {
  local boot_started=$1
  local node revision
  node="$(node_field "$node_log" node_id)"; revision="$(node_field "$node_log" registration_revision)"
  remember node_a "$node"
  local code=0
  ops assignment assign --request assign-ungranted.json --world "$WORLD_ID" --channel "$CHANNEL_ID" --node-id "$node" --revision "$revision" || code=$?
  [[ $code == 6 ]] || fail "assignment without an exact-scope grant exit=$code"
  # #935: the node activates the scope's current native entry Content issuance before its
  # Channel runtime exists. Issuance requires an exact-scope operation-4 grant.
  code=0
  ops content activate --request content-ungranted.json --world "$WORLD_ID" --channel "$CHANNEL_ID" --sequence 1 --previous empty || code=$?
  [[ $code == 6 ]] || fail "content activation without an exact-scope grant exit=$code"
  node_deployment_grants
  ops content activate --request content-1.json --world "$WORLD_ID" --channel "$CHANNEL_ID" --sequence 1 --previous empty
  ops content activate --request content-1.json
  local christmas
  christmas="$(christmas_rows)"
  if [[ -n "$christmas" ]]; then
    local christmas_epoch
    christmas_epoch="$({
      echo 'PREPARE node_boot_christmas(UUID, UUID, TEXT, TEXT) AS'
      cat "$GAME_SOURCE/tools/qualification/node_boot/christmas_epoch.sql"
      printf "EXECUTE node_boot_christmas('%s', '%s', '%s', '%s');\n" "$WORLD_ID" "$CHANNEL_ID" "$WORLD_DIGEST" "$MAP_REVISION"
    } | psql_admin oteryn_node_boot)"
    [[ "$christmas_epoch" == 1 ]] || { fail "Christmas epoch fixture"; return 1; }
    evidence "world_epoch=1 source=qualification_fixture seasonal_event=christmas"
  fi
  retire_seasonal_raid oteryn_node_boot "$WORLD_ID" || return 1
  if [[ -n "$(node_boot_row_selection a30)" && "${OTERYN_E2E_ROW_PART:-0}" != 1 ]]; then
    hold_bosses oteryn_node_boot "$WORLD_ID" "$CHANNEL_ID" || return 1
  fi
  local -a report_args=()
  assignment_report_args
  if soulpit_instance_enabled; then assign_soulpit_instance "$SOULPIT_INSTANCE_ID" "$node" "$revision"; fi
  ops assignment assign --request assign-a.json --world "$WORLD_ID" --channel "$CHANNEL_ID" --node-id "$node" --revision "$revision" "${report_args[@]}"
  await_log "event=content_activated .*activation_sequence=1 " "$NODE_ACTIVATION_WAIT_SECONDS" || return 1
  local ready_deadline=$((SECONDS + NODE_ACTIVATION_WAIT_SECONDS))
  await_log "event=readiness .*ready=true" "$NODE_ACTIVATION_WAIT_SECONDS" || return 1
  python3 "$GAME_SOURCE/tools/qualification/node_boot/boot_stages.py" \
    "$node_log" "$NODE_ACTIVATION_WAIT_SECONDS" || return 1
  assert_ready_activation "$node_log" oteryn_node_boot "$WORLD_ID" "$CHANNEL_ID" "$ready_deadline" "$NODE_PID" || return 1
  if soulpit_instance_enabled; then assert_soulpit_instance_ready "$SOULPIT_INSTANCE_ID" "$node" "$revision"; fi
  if [[ -n "$christmas" ]]; then
    await_log 'event=seasonal_calendar .*detail="reset_epoch=1 active=\[\\"christmas\\"\]"$' 60
    remember node_seasonal_fixture christmas_epoch_1
  fi
  # The canonical manifest makes each validation substantial. Prove the same
  # stale-predecessor rejection against the now-active sequence 1, without
  # spending the unassigned node's unchanged wait on this independent negative.
  code=0
  ops content activate --request content-stale.json --world "$WORLD_ID" --channel "$CHANNEL_ID" --sequence 2 --previous empty || code=$?
  [[ $code == 6 ]] || fail "stale content activation predecessor exit=$code"
  [[ "$(echo 'SELECT count(*) FROM game_content_activations' | psql_admin oteryn_node_boot)" == 1 ]] || fail "content activation rows"
  if [[ "$NODE_BOOT_WORLD" == 1 || "$NODE_BOOT_SPELLS" == 1 ]]; then
    # Full-manifest admission initializes Prey against committed reset history.
    # Use the Control initializer for both the bundle and the native entry fixture.
    local epoch_result epoch_bundle=none epoch_digest_sql=NULL
    if [[ "$NODE_BOOT_WORLD" == 1 ]]; then
      epoch_bundle=compiled
      epoch_digest_sql="'$WORLD_DIGEST'"
    fi
    epoch_result="$({
      echo 'PREPARE node_boot_world_epoch(UUID, UUID, TEXT, TEXT) AS'
      cat "$GAME_SOURCE/tools/qualification/node_boot/world_epoch.sql"
      printf "EXECUTE node_boot_world_epoch('%s', '%s', %s, '%s');\n" "$WORLD_ID" "$CHANNEL_ID" "$epoch_digest_sql" "$MAP_REVISION"
      printf "EXECUTE node_boot_world_epoch('%s', '%s', %s, '%s');\n" "$WORLD_ID" "$CHANNEL_ID" "$epoch_digest_sql" "$MAP_REVISION"
    } | psql_admin oteryn_node_boot)"
    if [[ -n "${christmas:-}" ]]; then
      [[ "$epoch_result" == $'f\nf' ]] || fail "Christmas fixture epoch zero replay"
      evidence "world_epoch_history=0 source=qualification_fixture replay=idempotent"
    else
      [[ "$epoch_result" == $'t\nf' ]] || fail "World epoch initialization/replay"
      evidence "world_epoch=0 source=control_initializer bundle=$epoch_bundle content=issued replay=idempotent"
    fi
  fi
  local control_socket_mode="uid${SERVICE_UID}_0600"
  node_running "$NODE_PID" "$node_log" || return 1
  if [[ "$NODE_BOOT_UNPRIVILEGED" == 1 ]]; then
    [[ "$(stat -c %a "$BASE/run/control.sock")" == 600 ]] || fail "control socket mode"
    control_socket_mode=0600
  else
    [[ "$(sudo stat -c '%u %a' "$BASE/run/control.sock")" == "$SERVICE_UID 600" ]] || fail "control socket mode"
  fi
  [[ "$(echo 'SELECT count(*) FROM game_node_registrations' | psql_admin oteryn_node_boot)" == 1 ]] || fail "operator registered an incarnation"
  evidence "world_boot_seconds=$((SECONDS - boot_started)) world_bundle=$NODE_BOOT_WORLD"
  evidence "node registered=1 assignment=operator ungranted=refused content_activation=sequence_1 content_ungranted=refused content_replay=exact content_stale=refused readiness=true control_socket=$control_socket_mode"
}

control_socket_peer() {
  node_running "$NODE_PID" "$node_log" || return 1
  if [[ "$NODE_BOOT_UNPRIVILEGED" == 1 ]]; then
    timeout 30s python3 - "$BASE/run/control.sock" <<'PY_PEER' || return 1
import json
import socket
import sys
import time

deadline = time.monotonic() + 25
while True:
    with socket.socket(socket.AF_UNIX) as peer:
        peer.settimeout(3)
        peer.connect(sys.argv[1])
        peer.sendall(b"health\n")
        peer.shutdown(socket.SHUT_WR)
        with peer.makefile("rb") as response:
            line = response.readline(65537)
    if len(line) > 65536 or not line.endswith(b"\n"):
        raise SystemExit("qualification peer received an incomplete health response")
    health = json.loads(line)
    if not isinstance(health, dict) or type(health.get("readiness")) is not bool:
        raise SystemExit("qualification peer received invalid readiness")
    if health["readiness"]:
        break
    # The pool can briefly have no idle connections while the node is ready.
    if time.monotonic() >= deadline:
        raise SystemExit("qualification peer did not receive ready health")
    time.sleep(0.05)
PY_PEER
    evidence "control_socket current_uid_peer=accepted service_user_isolation=unverified"
    return 0
  fi
  sudo -u "$SERVICE_USER" python3 - "$BASE/run/control.sock" "${INTENT_OPERATIONS[0]}" <<'PY'
import socket, sys
s = socket.socket(socket.AF_UNIX)
s.connect(sys.argv[1])
try:
    s.sendall(sys.argv[2].encode() + b"\n")
    s.shutdown(socket.SHUT_WR)
    answer = s.recv(64)
except OSError:
    answer = b""
sys.exit(0 if answer == b"" else 1)
PY
  evidence "control_socket service_user_peer=closed"
}

settled() { # command: ask again, at most three times, while the outcome stays ambiguous (exit 7)
  local attempt code=7
  for attempt in 1 2 3; do
    if "$@"; then return 0; else code=$?; fi
    [[ $code == 7 ]] || return "$code"
    evidence "bootstrap_outcome=ambiguous retry=same_operation_id attempt=$attempt"
  done
  return "$code"
}
character_bootstrap() { # §4.5 Characters from real Platform intents
  node_running "$NODE_PID" "$node_log" || return 1
  local index=0 account operation name requested_vocation failed=0 vocation="${NODE_BOOT_PROFILE^}"
  [[ "$NODE_BOOT_PROFILE" != explorer ]] || vocation=Knight
  for account in "${BOOTSTRAP_ACCOUNTS[@]}"; do
    operation="${INTENT_OPERATIONS[$index]}"
    name="${INTENT_NAMES[$index]}"
    index=$((index + 1))
    requested_vocation="$vocation"
    [[ "$account" != "$LIGHT_ACCOUNT_ID" && "$account" != "$C16C_ACCOUNT_ID" && "$account" != "$G23_ACCOUNT" && "$account" != "$G02_ACCOUNT" ]] || requested_vocation=Sorcerer
    [[ "$account" != "$W10_ACCOUNT_ID" && "$account" != "$W11_ACCOUNT_ID" && "$account" != "$W11_CLIENT_ACCOUNT" ]] || requested_vocation=Knight
    [[ "$account" != "$W02_ACCOUNT" && "$account" != "$W03_ACCOUNT" && "$account" != "$W13_ACCOUNT" && "$account" != "$W21_ACCOUNT" && "$account" != "$C17D_ACCOUNT" && "$account" != "$I19_ACCOUNT" ]] || requested_vocation=Knight
    [[ "$account" != "$C11_ACCOUNT_ID" && "$account" != "$C12_MONK_ACCOUNT" && "$account" != "$G13_MONK_ACCOUNT" && "$account" != "$W15D_ACCOUNT" ]] || requested_vocation=Monk
    [[ "$account" != "$I17_ACCOUNT" ]] || requested_vocation=Paladin
    [[ "$account" != "$C06_CASTER_ACCOUNT" && "$account" != "$C05_EXIVA_ACCOUNT" && "$account" != "$E2EF5_CASTER_ACCOUNT" && "$account" != "$C20A_ACCOUNT" && "$account" != "$C20B_ACCOUNT" ]] || requested_vocation=Sorcerer
    [[ "$account" != "$C02_SORCERER_ACCOUNT" && "$account" != "$C10_ACCOUNT" && "$account" != "$C17B_ACCOUNT" ]] || requested_vocation=Sorcerer
    [[ "$account" != "$C19B_SORCERER_ACCOUNT" ]] || requested_vocation=Sorcerer
    [[ "$account" != "$C19B_DRUID_ACCOUNT" ]] || requested_vocation=Druid
    [[ "$account" != "$C19B_PALADIN_ACCOUNT" ]] || requested_vocation=Paladin
    [[ "$account" != "$C19B_KNIGHT_ACCOUNT" ]] || requested_vocation=Knight
    [[ "$account" != "$C19B_MONK_ACCOUNT" ]] || requested_vocation=Monk
    [[ "$account" != "$C07_ACCOUNT" ]] || requested_vocation=Sorcerer
    [[ "$account" != "$C02_DRUID_ACCOUNT" ]] || requested_vocation=Druid
    [[ "$account" != "$C08_ACCOUNT" ]] || requested_vocation=Knight
    [[ "$account" != "$S13_CASTER_ACCOUNT" ]] || requested_vocation=Sorcerer
    [[ "$account" != "$S13C_ACCOUNT" && "$account" != "$M11A_ACCOUNT" && "$account" != "$M11A_CLIENT_ACCOUNT" && "$account" != "$M11B_ACCOUNT" && "$account" != "$M11B_CLIENT_ACCOUNT" && "$account" != "$S04C_ACCOUNT" && "$account" != "$S04C_CLIENT_ACCOUNT" ]] || requested_vocation=Sorcerer
    [[ "$account" != "$P22D_CLIENT_ACCOUNT" ]] || requested_vocation=Sorcerer
    [[ "$account" != "$C17D_CLIENT_ACCOUNT" ]] || requested_vocation=Knight
    [[ "$account" != "$C13_OWNER_ACCOUNT" && "$account" != "$C20A_CLIENT_ACCOUNT" && "$account" != "$C17A_CLIENT_ACCOUNT" && "$account" != "$C17B_CLIENT_ACCOUNT" && "$account" != "$S13_CLIENT_CASTER_ACCOUNT" ]] || requested_vocation=Sorcerer
    [[ "$account" != "$P07_ACCOUNT" ]] || requested_vocation=Sorcerer
    [[ "$account" != "$P02_ACCOUNT" && "$account" != "$SOULPIT_ACCOUNT" && "$account" != "$M06_ACCOUNT" && "$account" != "$W16_ACCOUNT" ]] || requested_vocation=Knight
    [[ "$account" != "$C03_KNIGHT_ACCOUNT" ]] || requested_vocation=Knight
    [[ "$account" != "$C03_SORCERER_ACCOUNT" ]] || requested_vocation=Sorcerer
    [[ "$account" != "$S16A_ACCOUNT" && "$account" != "$S16B_ACCOUNT" && "$account" != "$W22B_ACCOUNT" && "$account" != "$S16B_CLIENT_ACCOUNT" && "$account" != "$S04B_FIRST_ACCOUNT" && "$account" != "$S04B_SECOND_ACCOUNT" ]] || requested_vocation=Knight
    if ! timeout --kill-after=5s 60s python3 "$GAME_SOURCE/tools/qualification/game_platform/composition.py" bootstrap \
      "$WORK" "$account" "$WORLD_ID" "$operation" "${INTERPRETATION[@]}" "$name" "$requested_vocation"; then
      echo "platform intent issue failed for operation $operation"
      failed=1
      continue
    fi
    if [[ "$NODE_BOOT_WORLD/$NODE_BOOT_SPELLS/$index" == 0/0/1 ]]; then
      timeout --kill-after=5s 300s python3 "$GAME_SOURCE/tools/qualification/node_boot/bootstrap_intent_transport_recovers.py" \
        "$GP_PG_CONTAINER" "$WORK/portal-report.json" \
        "${as_operator[@]}" env "${NODE_GAMEPLAY_ENV[@]}" "$BASE/bin/oteryn-game-ops" --config "$BASE/ops/ops.toml" \
        character bootstrap --socket "$BASE/run/control.sock" --operation-id "$operation" \
        || fail bootstrap_intent_transport_recovers
    else
      # Exit 7 is an ambiguous outcome: the tool asks for the same operation id again, which the
      # exact retry below does. That retry still has to succeed.
      ops_within 60 character bootstrap --socket "$BASE/run/control.sock" --operation-id "$operation" \
        || { [[ $? == 7 ]] && evidence "bootstrap_outcome=ambiguous retry=same_operation_id"; } \
        || { failed=1; continue; }
    fi
    # An exact retry of the same operation id is idempotent.
    settled ops_within 60 character bootstrap --socket "$BASE/run/control.sock" --operation-id "$operation" || failed=1
  done
  [[ $failed == 0 ]] || fail "Character bootstrap"
  evidence "characters=${#BOOTSTRAP_ACCOUNTS[@]} source=platform_intents path=control_socket retry=idempotent"
  [[ "$NODE_BOOT_WORLD" != 1 ]] || seed_mainland_home oteryn_node_boot "$WORLD_ID" || fail "mainland home town seed"
}

# A Character of the Newhaven starter has no bank, parcels or market until it has left the island,
# and the rows do not play that journey. The home town is written before the first login, because
# the server fixes it there. Targuna (34) is a mainland town that no row uses as its scene.
seed_mainland_home() {
  local database="$1" world="$2" junior
  junior="$(psql_admin "$database" <<SQL
INSERT INTO game_character_home_towns (character_id, town_id)
SELECT character_id, 34 FROM game_character_roots WHERE world_id = '$world'
ON CONFLICT (character_id) DO NOTHING;
SELECT count(*) FROM game_character_roots r LEFT JOIN game_character_home_towns h USING (character_id)
WHERE r.world_id = '$world' AND COALESCE(h.town_id, 33) = 33;
SQL
)" || return 1
  [[ "$junior" == 0 ]] || return 1
  evidence "mode=seeded prerequisites=mainland-home-town world=$world town=34 reason=the-departure-from-Newhaven-is-not-played"
}

legacy_d150_seed() {
  psql_admin oteryn_node_boot -v account="$ACCOUNT_ID" -v world="$WORLD_ID" \
    -v profile="${INTERPRETATION[0]}" -v ruleset="${INTERPRETATION[1]}" -v content="${INTERPRETATION[2]}" \
    < "$GAME_SOURCE/tools/qualification/node_boot/legacy_d150.sql"
  evidence "d150_fixture=historical_tag3 database=disposable birth=null phase=before_node_launch"
}

legacy_d150_register_starter() {
  # Migration 0982 registers the preceding Control interpretation for assigned Worlds.
  ops character interpretation --profile "${INTERPRETATION[0]}" --ruleset "${INTERPRETATION[1]}" \
    --content "${INTERPRETATION[2]}" --starter "${INTERPRETATION[3]}"
  local registered
  registered="$(psql_admin oteryn_node_boot -v account="$ACCOUNT_ID" -v world="$WORLD_ID" \
    -v starter="${INTERPRETATION[3]}" <<'SQL'
SELECT EXISTS (
    SELECT 1
      FROM game_character_roots r
      JOIN game_world_registered_starter_revisions s USING (world_id, starter_template_revision)
      CROSS JOIN (
          SELECT interpretation_revision, starter_template_revision
            FROM game_character_interpretations
           ORDER BY interpretation_revision DESC LIMIT 1
      ) current_interpretation
     WHERE r.account_id = :'account'::uuid AND r.world_id = :'world'::uuid
       AND r.creation_vocation IS NULL AND r.starter_template_revision = 'nb-starter-1'
       AND s.interpretation_revision < current_interpretation.interpretation_revision
       AND current_interpretation.starter_template_revision = :'starter'
);
SQL
)"
  [[ "$registered" == t ]] || { fail "D150 historical starter registration"; return 1; }
  evidence "d150_starter_history=registered historical=nb-starter-1 current=${INTERPRETATION[3]}"
}

capture_e01() {
  [[ "$NODE_BOOT_WORLD" == 1 && "$NODE_BOOT_SPELLS" == 0 && "${NODE_BOOT_D150_LEGACY:-0}" == 0 ]] || return 0
  local case_name=gameplay_transport::monk_save::postgres_tests::e01_shop_bank_relog::e01_npc_shop_and_bank_persist_after_fresh_login
  local selected shard proof started=$SECONDS
  selected="$(python3 "$GAME_SOURCE/tools/qualification/node_boot/row_selection.py" E01.client)" || return 1
  [[ "$selected" != 0 ]] || return 0
  [[ "$selected" == 1 ]] || return 1
  if ! shard="$(python3 "$GAME_SOURCE/tools/repository/check_dispatch_pg_shards.py" 24 --test "$case_name")" \
    || ! proof="$(OTERYN_TEST_POSTGRES_ADMIN_URL="$TEST_ADMIN_URL" OTERYN_DISPATCH_PG_SHARD="$shard" \
    timeout --kill-after=10s 2400s cargo +1.100.1 test --locked -p oteryn-gameplay-dispatch --all-features --lib "$case_name" -- --exact --nocapture 2>&1)" \
    || ! grep -qx 'POSTGRES_COMPLETED E01 shop and bank' <<< "$proof"; then
    printf '%s\n' "${proof:+${proof//"$TEST_ADMIN_URL"/[redacted]}}"
    # client_replay.py fails only E01.client for this; the other rows still run.
    echo "SEAM_EVIDENCE e01_dispatch_capture status=FAIL seconds=$((SECONDS - started))"
    return 0
  fi
  # The E01.client row reports the one indexed verdict; this dispatch proof is only evidence.
  echo "SEAM_EVIDENCE e01_dispatch_capture status=PASS seconds=$((SECONDS - started)) evidence=shop-bank-and-fresh-login"
}

seam_stages() { # §4.6 every #823 stage against the node's own port
  if [[ -n "${NODE_PID:-}" ]]; then node_running "$NODE_PID" "$node_log" || return 1; fi
  if [[ -n "${E2E_ALL_CAPTURE_DIR:-}" ]]; then
    [[ -z "${S16A_CAPTURE_STATUS:-}" ]] || echo "SEAM_EVIDENCE s16a_dispatch_capture status=$S16A_CAPTURE_STATUS"
    capture_e01
  fi
  if [[ "${NODE_BOOT_D150_LEGACY:-0}" == 0 ]] &&
    [[ -z "${NODE_BOOT_LIBTEST:-}" || "${NODE_BOOT_LIFECYCLE:-}" == native_reference ]]; then
    local spawn_proof spawn_test=node::serve::qualification_fixture::tests::qualification_spawn_transaction_returns_pool_and_bounds_backend
    local spawn_command
    if [[ -n "${NODE_BOOT_LIBTEST:-}" ]]; then
      spawn_command=("$NODE_BOOT_LIBTEST" "$spawn_test" --exact)
    else
      spawn_command=(cargo +1.100.1 test --locked -p oteryn-game-server --lib
        "${NODE_CLOCK_FEATURES[@]}" "${NODE_SPAWN_FEATURES[@]}" "$spawn_test" -- --exact)
    fi
    spawn_proof="$(OTERYN_TEST_POSTGRES_ADMIN_URL="$ADMIN_URL" "${spawn_command[@]}")" || {
      printf '%s\n' "$spawn_proof"
      return 1
    }
    printf '%s\n' "$spawn_proof"
    grep -q '^test result: ok\. 1 passed; 0 failed; 0 ignored;' <<< "$spawn_proof" || {
      printf '%s\n' 'Spawn PostgreSQL proof did not execute exactly one passing test' >&2
      return 1
    }
  fi
  # The bootstrap evidence ages past five seconds, so each admission fetches its own.
  sleep 6
  local qualification=qualification::node_boot_seam_against_running_node
  local test_filter=(--ignored --exact --nocapture)
  local test_env=()
  if [[ "${NODE_BOOT_D150_LEGACY:-0}" == 1 ]]; then
    test_env+=("NODE_BOOT_D150_LEGACY=1")
  fi
  if [[ "$NODE_BOOT_SPELLS" == 1 ]]; then
    qualification=qualification::node_boot_spells_against_running_node
    test_env=("RUST_MIN_STACK=${RUST_MIN_STACK:-16777216}")
    if [[ "${NODE_BOOT_FORGE_FIXTURE_PROOF:-0}" == 1 ]]; then
      qualification=lifted_tests_auto::qualification_forge_spawn::qualification_forge_spawn_first_appearance_carries_explicit_classification
      test_filter=(--exact --nocapture)
    fi
  fi
  if [[ "$NODE_BOOT_WORLD" == 1 ]]; then
    test_env+=("NODE_BOOT_CAST_EVIDENCE_LOG=$node_log" "NODE_BOOT_WORLD_BUNDLE=$BASE/world/world.otbundle" "NODE_BOOT_WORLD_PIN=$BASE/world/world.json" "NODE_BOOT_MAP_REVISION=$MAP_REVISION" "RUST_MIN_STACK=${RUST_MIN_STACK:-67108864}")
    if [[ -n "${OTERYN_QUALIFICATION_CLOCK_FILE:-}" ]]; then
      test_env+=("NODE_BOOT_STEP_CLOCK_LOG=$node_log")
    fi
    local extra_accounts row_batch
    row_batch="$(node_boot_row_selection batch)"
    test_env+=("OTERYN_E2E_ROW_BATCH=$row_batch")
    test_env+=("NODE_BOOT_C20D_ACCOUNT=$C20D_ACCOUNT" "NODE_BOOT_E03_CLIENT_ACCOUNT=$E03_CLIENT_ACCOUNT"
      "NODE_BOOT_I08_ACCOUNT=$I08_ACCOUNT" "NODE_BOOT_C20B_ACCOUNT=$C20B_ACCOUNT"
      "NODE_BOOT_I17_ACCOUNT=$I17_ACCOUNT"
      "NODE_BOOT_W02_ACCOUNT=$W02_ACCOUNT" "NODE_BOOT_W03_ACCOUNT=$W03_ACCOUNT"
      "NODE_BOOT_W13_ACCOUNT=$W13_ACCOUNT" "NODE_BOOT_W23_ACCOUNT=$W23_ACCOUNT"
      "NODE_BOOT_W15D_ACCOUNT=$W15D_ACCOUNT" "NODE_BOOT_W22B_ACCOUNT=$W22B_ACCOUNT" "NODE_BOOT_W21_ACCOUNT=$W21_ACCOUNT"
      "NODE_BOOT_E2EF5_CASTER_ACCOUNT=$E2EF5_CASTER_ACCOUNT" "NODE_BOOT_C17D_ACCOUNT=$C17D_ACCOUNT"
      "NODE_BOOT_C20A_ACCOUNT=$C20A_ACCOUNT"
      "NODE_BOOT_P10_ACCOUNT=$P10_ACCOUNT"
      "NODE_BOOT_W09_ACCOUNT=$W09_ACCOUNT" "NODE_BOOT_W15C_ACCOUNT=$W15C_ACCOUNT"
      "NODE_BOOT_C19B_SORCERER_ACCOUNT=$C19B_SORCERER_ACCOUNT" "NODE_BOOT_C19B_DRUID_ACCOUNT=$C19B_DRUID_ACCOUNT" "NODE_BOOT_C19B_PALADIN_ACCOUNT=$C19B_PALADIN_ACCOUNT" "NODE_BOOT_C19B_KNIGHT_ACCOUNT=$C19B_KNIGHT_ACCOUNT" "NODE_BOOT_C19B_MONK_ACCOUNT=$C19B_MONK_ACCOUNT" "NODE_BOOT_C07_ACCOUNT=$C07_ACCOUNT"
      "NODE_BOOT_C02_SORCERER_ACCOUNT=$C02_SORCERER_ACCOUNT" "NODE_BOOT_C02_DRUID_ACCOUNT=$C02_DRUID_ACCOUNT"
      "NODE_BOOT_C08_ACCOUNT=$C08_ACCOUNT" "NODE_BOOT_C10_ACCOUNT=$C10_ACCOUNT" "NODE_BOOT_C17B_ACCOUNT=$C17B_ACCOUNT"
      "NODE_BOOT_P17_CASTER_ACCOUNT=$P17_CASTER_ACCOUNT" "NODE_BOOT_P06_ACCOUNT=$P06_ACCOUNT"
      "NODE_BOOT_P07_ACCOUNT=$P07_ACCOUNT" "NODE_BOOT_P02_ACCOUNT=$P02_ACCOUNT" "NODE_BOOT_P18_ACCOUNT=$P18_ACCOUNT"
      "NODE_BOOT_P01_ACCOUNT=$P01_ACCOUNT" "NODE_BOOT_P22D_ACCOUNT=$P22D_ACCOUNT" "NODE_BOOT_SOULPIT_ACCOUNT=$SOULPIT_ACCOUNT" "NODE_BOOT_M06_ACCOUNT=$M06_ACCOUNT" "NODE_BOOT_W16_ACCOUNT=$W16_ACCOUNT"
      "NODE_BOOT_S13_CASTER_ACCOUNT=$S13_CASTER_ACCOUNT"
      "NODE_BOOT_S13C_ACCOUNT=$S13C_ACCOUNT" "NODE_BOOT_W11_CLIENT_ACCOUNT=$W11_CLIENT_ACCOUNT" "NODE_BOOT_M11A_ACCOUNT=$M11A_ACCOUNT" "NODE_BOOT_M11A_CLIENT_ACCOUNT=$M11A_CLIENT_ACCOUNT" "NODE_BOOT_M11B_ACCOUNT=$M11B_ACCOUNT" "NODE_BOOT_M11B_CLIENT_ACCOUNT=$M11B_CLIENT_ACCOUNT"
      "NODE_BOOT_I19_ACCOUNT=$I19_ACCOUNT" "NODE_BOOT_S04C_ACCOUNT=$S04C_ACCOUNT" "NODE_BOOT_S04C_CLIENT_ACCOUNT=$S04C_CLIENT_ACCOUNT"
      "NODE_BOOT_S16A_ACCOUNT=$S16A_ACCOUNT" "NODE_BOOT_S16B_ACCOUNT=$S16B_ACCOUNT"
      "NODE_BOOT_S16B_CLIENT_ACCOUNT=$S16B_CLIENT_ACCOUNT" "NODE_BOOT_S04B_FIRST_ACCOUNT=$S04B_FIRST_ACCOUNT"
      "NODE_BOOT_S04B_SECOND_ACCOUNT=$S04B_SECOND_ACCOUNT"
      "NODE_BOOT_P22D_CLIENT_ACCOUNT=$P22D_CLIENT_ACCOUNT"
      "NODE_BOOT_C13_OWNER_ACCOUNT=$C13_OWNER_ACCOUNT"
      "NODE_BOOT_M01_WALKER_ACCOUNT=$M01_WALKER_ACCOUNT"
      "NODE_BOOT_M01_PEER_ACCOUNT=$M01_PEER_ACCOUNT"
      "NODE_BOOT_C03_CLIENT_ACCOUNT=$C03_CLIENT_ACCOUNT" "NODE_BOOT_C03_KNIGHT_ACCOUNT=$C03_KNIGHT_ACCOUNT" "NODE_BOOT_C03_SORCERER_ACCOUNT=$C03_SORCERER_ACCOUNT"
      "NODE_BOOT_C20A_CLIENT_ACCOUNT=$C20A_CLIENT_ACCOUNT"
      "NODE_BOOT_E05_SELLER_ACCOUNT=$E05_SELLER_ACCOUNT"
      "NODE_BOOT_E05_BUYER_ACCOUNT=$E05_BUYER_ACCOUNT"
      "NODE_BOOT_E04_FIRST_ACCOUNT=$E04_FIRST_ACCOUNT"
      "NODE_BOOT_E04_SECOND_ACCOUNT=$E04_SECOND_ACCOUNT"
      "NODE_BOOT_P14_CLIENT_ACCOUNT=$P14_CLIENT_ACCOUNT"
      "NODE_BOOT_C17A_CLIENT_ACCOUNT=$C17A_CLIENT_ACCOUNT"
      "NODE_BOOT_C17B_CLIENT_ACCOUNT=$C17B_CLIENT_ACCOUNT"
      "NODE_BOOT_C17D_CLIENT_ACCOUNT=$C17D_CLIENT_ACCOUNT"
      "NODE_BOOT_S13_CLIENT_CASTER_ACCOUNT=$S13_CLIENT_CASTER_ACCOUNT"
      "NODE_BOOT_S05_BIDDER_ACCOUNT=$S05_BIDDER_ACCOUNT"
      "NODE_BOOT_N04_REPORTER_ACCOUNT=$N04_REPORTER_ACCOUNT")
    extra_accounts="$(IFS=,; echo "${EXTRA_WORLD_ACCOUNTS[*]}")"
    test_env+=("NODE_BOOT_EXTRA_WORLD_ACCOUNTS=$extra_accounts" "NODE_BOOT_G17_ACCOUNT=$G17_ACCOUNT" "NODE_BOOT_G01_ACCOUNT=$G01_ACCOUNT" "NODE_BOOT_G23_ACCOUNT=$G23_ACCOUNT" "NODE_BOOT_G02_ACCOUNT=$G02_ACCOUNT")
    [[ -z "$w11_rows" ]] || test_env+=("NODE_BOOT_W11_ACCOUNT=$W11_ACCOUNT_ID")
    test_env+=("NODE_BOOT_C11_ACCOUNT_ID=$C11_ACCOUNT_ID"
      "NODE_BOOT_Q_P04_ACCOUNT=$P04_ACCOUNT_ID" "NODE_BOOT_Q_P04_399_ACCOUNT=$P04_399_ACCOUNT_ID"
      "NODE_BOOT_Q_P04_400_ACCOUNT=$P04_400_ACCOUNT_ID")
    test_env+=("NODE_BOOT_EXIVA_ACCOUNT_ID=$C05_EXIVA_ACCOUNT" "NODE_BOOT_C05_TARGET_ACCOUNT=$C05_TARGET_ACCOUNT")
    test_env+=("NODE_BOOT_C06_CASTER_ACCOUNT=$C06_CASTER_ACCOUNT" "NODE_BOOT_C06_PEER_ACCOUNT=$C06_PEER_ACCOUNT"
      "NODE_BOOT_C12_MONK_ACCOUNT=$C12_MONK_ACCOUNT" "NODE_BOOT_G13_MONK_ACCOUNT=$G13_MONK_ACCOUNT" "NODE_BOOT_PLATFORM_GRANT_DIR=$WORK"
      "NODE_BOOT_PLATFORM_GRANT_ACCOUNTS=$C06_CASTER_ACCOUNT,$C06_PEER_ACCOUNT,$C12_MONK_ACCOUNT,$C02_SORCERER_ACCOUNT,$C02_DRUID_ACCOUNT")
    test_env+=("NODE_BOOT_PACKET_ACCOUNT_ID=$PACKET_ACCOUNT_ID" "NODE_BOOT_PACKET_SECOND_ACCOUNT_ID=$SECOND_PACKET_ACCOUNT_ID" "NODE_BOOT_LIGHT_ACCOUNT_ID=$LIGHT_ACCOUNT_ID" "NODE_BOOT_W10_ACCOUNT_ID=$W10_ACCOUNT_ID" "NODE_BOOT_C16C_ACCOUNT_ID=$C16C_ACCOUNT_ID")
  fi
  if [[ "$NODE_BOOT_WORLD" == 1 && ${STATUS[pvp_character_bootstrap]:-} == PASS ]]; then
    # MP01's PvP rows run against the Open PvP World's own node and database.
    test_env+=("NODE_BOOT_PVP_ADDRESS=127.0.0.1:$PVP_GAME_PORT" "NODE_BOOT_PVP_CONTROL_SOCKET=$PVP_BASE/run/control.sock"
      "NODE_BOOT_PVP_DATABASE_URL=${ADMIN_URL%/*}/$PVP_DATABASE" "NODE_BOOT_PVP_WORLD_ID=$PVP_WORLD_ID"
      "NODE_BOOT_PVP_CHANNEL_ID=$PVP_CHANNEL_ID" "NODE_BOOT_PVP_ACCOUNT_ID=${PVP_ACCOUNT_IDS[0]}"
      "NODE_BOOT_PVP_SECOND_ACCOUNT_ID=${PVP_ACCOUNT_IDS[1]}"
      "NODE_BOOT_PVP_ADVENTURER_ACCOUNT=${PVP_ACCOUNT_IDS[2]}" "NODE_BOOT_PVP_KILLER_ACCOUNT=${PVP_ACCOUNT_IDS[3]}"
      "NODE_BOOT_PVP_CONSUMPTION_ACCOUNT=${PVP_ACCOUNT_IDS[4]}" "NODE_BOOT_PVP_SERVICES_ACCOUNT=${PVP_ACCOUNT_IDS[5]}"
      "NODE_BOOT_PVP_CASTER_ACCOUNT=${PVP_ACCOUNT_IDS[6]}" "NODE_BOOT_PVP_CONSUMPTION_KILLER_ACCOUNT=${PVP_ACCOUNT_IDS[7]}"
      "NODE_BOOT_PVP_TWIST_KILLER_ACCOUNT=${PVP_ACCOUNT_IDS[8]}" "NODE_BOOT_PVP_SERVICES_KILLER_ACCOUNT=${PVP_ACCOUNT_IDS[9]}")
  fi
  # Row selection, fail-fast and the no-progress watchdog belong to the seam harness.
  local knob
  for knob in NODE_BOOT_E2E_ONLY NODE_BOOT_NO_FAILFAST NODE_BOOT_NO_PROGRESS_S OTERYN_E2E_INTERACTION_SWEEP_BATCH OTERYN_E2E_ITEM_SWEEP_BATCH OTERYN_E2E_ITEM_SWEEP_VOCATION OTERYN_E2E_NPC_SWEEP_BATCH; do
    [[ -z "${!knob+x}" ]] || test_env+=("$knob=${!knob}")
  done
  local staged_manifest="${NODE_GAMEPLAY_ENV[0]:-}"
  staged_manifest="${staged_manifest#OTERYN_NATIVE_GAMEPLAY_MANIFEST=}"
  local test_dir="$PWD"
  local test_command=(cargo +1.100.1 test --locked -p oteryn-game-server --lib "${NODE_CLOCK_FEATURES[@]}" "${NODE_SPAWN_FEATURES[@]}"
    "$qualification" -- "${test_filter[@]}")
  if [[ -n "${NODE_BOOT_LIBTEST:-}" ]]; then
    # Cargo runs each test with its package directory as the working directory.
    test_dir="$GAME_SOURCE/apps/game-server"
    test_command=("$NODE_BOOT_LIBTEST" "$qualification" "${test_filter[@]}")
  fi
  (
    cd "$test_dir"
    env "${NODE_GAMEPLAY_ENV[@]}" "${test_env[@]}" \
      NODE_BOOT_ASSERTED_LOGOUT_LOG="${node_log:-}" \
      NODE_BOOT_SPELL_MANIFEST="$staged_manifest" \
      NODE_BOOT_CONTROL_SOCKET="$BASE/run/control.sock" \
      NODE_BOOT_ADDRESS="127.0.0.1:${NODE_BOOT_GAME_PORT:-17181}" \
      NODE_BOOT_GAMEPLAY_CERT="$WP5_PKI/gameplay.crt" \
      NODE_BOOT_DATABASE_URL="$ADMIN_URL" \
      NODE_BOOT_WORLD_ID="$WORLD_ID" NODE_BOOT_CHANNEL_ID="$CHANNEL_ID" \
      WP5_S3A_PORT="$WP5_PORT" WP5_S3A_SERVER_NAME="${WP5_SERVER_NAME:-source.test}" \
      WP5_S3A_SOURCE_AUTHORITY="${WP5_SOURCE_AUTHORITY:-platform}" WP5_S3A_ROUTE_REVISION="${WP5_ROUTE_REVISION:-route-s3b-1}" \
      WP5_S3A_CA_CERT="$WP5_PKI/server-ca.crt" \
      WP5_S3A_CLIENT_CERT="$WP5_PKI/client.crt" WP5_S3A_CLIENT_KEY="$WP5_PKI/client.key" \
      WP5_S3A_ACCOUNT_ID="$ACCOUNT_ID" WP5_S3B_SECOND_ACCOUNT_ID="$SECOND_ACCOUNT_ID" \
      WP5_S3B_FRESH_KEY_ID="$FRESH_KEY_ID" WP5_S3B_FRESH_KEY_SEED="$FRESH_SEED_HEX" \
      WP5_S3B_RECOVERY_KEY_ID="$RECOVERY_KEY_ID" WP5_S3B_RECOVERY_KEY_SEED="$RECOVERY_SEED_HEX" \
      "${test_command[@]}"
  )
}

graceful_shutdown() { # ready=false first, socket removed
  node_running "$NODE_PID" "$node_log" || return 1
  node_signal -TERM "$NODE_PID"
  node_stopped_cleanly "$NODE_PID" || return 1
  grep -q "event=readiness .*ready=false" "$node_log" || fail "no ready=false on shutdown"
  grep -q "event=shutdown .*state=complete" "$node_log" || fail "no clean shutdown"
  [[ ! -e "$BASE/run/control.sock" ]] || fail "socket left after graceful shutdown"
  [[ "$(echo 'SELECT bool_or(ready) FROM game_durability_admission_runtime_guards' | psql_admin oteryn_node_boot)" == f ]] || fail "guard still ready"
  report_holder_tag_summary "$node_log"
  evidence "shutdown ready=false socket=removed"
}

restart_without_supersession() { # fails at S2 custody, never ready
  ops authorization issue --file launch-b.json --binding node-boot-b
  write_node_config launch-b.json
  local code=0
  "${as_service[@]}" env "${NODE_GAMEPLAY_ENV[@]}" timeout 120 "$BASE/bin/oteryn-game-server" \
    serve --config "$BASE/node/node.toml" "${NODE_NPC_ARGS[@]}" 2> "$WORK/restart.log" || code=$?
  cat "$WORK/restart.log"
  [[ $code == 13 ]] || fail "restart without supersession exit=$code"
  local line node revision
  line="$(grep 'event=registered' "$WORK/restart.log")"
  node="$(sed -n 's/.*node_id=\([^ ]*\).*/\1/p' <<<"$line")"
  revision="$(sed -n 's/.*registration_revision=\([0-9]*\).*/\1/p' <<<"$line")"
  ops registration revoke --node-id "$node" --revision "$revision"
  evidence "restart_without_supersession=refused_at_custody exit=13"
}

superseding_replacement() { # claims custody, ready by CAS after replace
  ops authorization issue --file launch-c.json --binding node-boot-c --supersedes "$node_a"
  write_node_config launch-c.json
  : > "$node_log"
  start_node "$SOULPIT_REPLACEMENT_INSTANCE_ID"
  await_log awaiting_assignment 120
  local node revision
  node="$(node_field "$node_log" node_id)"; revision="$(node_field "$node_log" registration_revision)"
  remember node_c "$node"
  local -a report_args=()
  assignment_report_args
  if soulpit_instance_enabled; then assign_soulpit_instance "$SOULPIT_REPLACEMENT_INSTANCE_ID" "$node" "$revision"; fi
  ops assignment replace --request replace-c.json --world "$WORLD_ID" --channel "$CHANNEL_ID" --node-id "$node" --revision "$revision" "${report_args[@]}"
  # A new incarnation starts with no active Content and reactivates only the current issuance.
  await_log "event=content_activated .*activation_sequence=1 " "$NODE_ACTIVATION_WAIT_SECONDS" || return 1
  local ready_deadline=$((SECONDS + NODE_ACTIVATION_WAIT_SECONDS))
  await_log "event=readiness .*ready=true" "$NODE_ACTIVATION_WAIT_SECONDS" || return 1
  assert_ready_activation "$node_log" oteryn_node_boot "$WORLD_ID" "$CHANNEL_ID" "$ready_deadline" "$NODE_PID" || return 1
  if soulpit_instance_enabled; then assert_soulpit_instance_ready "$SOULPIT_REPLACEMENT_INSTANCE_ID" "$node" "$revision"; fi
  node_signal -TERM "$NODE_PID"
  node_stopped_cleanly "$NODE_PID" || return 1
  grep -q "event=shutdown .*state=complete" "$node_log" || fail "replacement did not shut down cleanly"
  evidence "replacement=superseding custody=claimed content=reactivated_current_issuance readiness=cas"
}

signal_before_ready() { # SIGTERM in the assignment wait: clean exit, never ready
  ops authorization issue --file launch-e.json --binding node-boot-e --supersedes "$node_c"
  write_node_config launch-e.json
  : > "$node_log"
  start_node ""
  await_log awaiting_assignment 120
  node_signal -TERM "$NODE_PID"
  local stopped=0
  node_stopped_cleanly "$NODE_PID" || stopped=1
  cat "$node_log"
  [[ $stopped == 0 ]] || fail "signal in the assignment wait"
  grep -q 'event=shutdown .*signal before ready' "$node_log" || fail "no pre-ready shutdown event"
  ! grep -q "event=readiness .*ready=true" "$node_log" || fail "ready published after the signal"
  [[ ! -e "$BASE/run/control.sock" ]] || fail "socket left after a pre-ready signal"
  [[ "$(echo 'SELECT bool_or(ready) FROM game_durability_admission_runtime_guards' | psql_admin oteryn_node_boot)" == f ]] || fail "guard became ready"
  evidence "signal_in_assignment_wait exit=0 ready=never socket=absent"
}

# The Open PvP World (world_type=2) of the World pass, beside the unchanged no-PvP World.
# One `serve` process serves one World/Channel scope (node/config.rs ScopeConfig), and one
# database holds one live node's S2 custody (native_admission_source.rs, custody claim),
# so this World gets its own database in the same PostgreSQL container and its own node.
# Platform, PKI, secrets, binaries, bundle and gameplay inputs are shared; the steps mirror
# operator_setup, node_deployment_grants, node_complete_assignment and character_bootstrap.
pvp_ops() { "${as_operator[@]}" env "${NODE_GAMEPLAY_ENV[@]}" "$BASE/bin/oteryn-game-ops" --config "$PVP_BASE/ops/ops.toml" "$@"; }
pvp_ops_within() { # seconds arguments: the same tool with a limit on one call
  local limit=$1; shift
  "${as_operator[@]}" timeout --kill-after=5s "${limit}s" env "${NODE_GAMEPLAY_ENV[@]}" "$BASE/bin/oteryn-game-ops" --config "$PVP_BASE/ops/ops.toml" "$@"
}
pvp_fail() { echo "--- PvP node log"; tail -n 120 "$WORK/pvp-node.log" 2>/dev/null || true; fail "$@"; }
pvp_await_log() { # pattern seconds
  for _ in $(seq 1 "$2"); do
    grep -q "$1" "$WORK/pvp-node.log" && return 0
    if node_exited "$PVP_NODE_PID"; then
      grep -q "$1" "$WORK/pvp-node.log" && return 0
      node_running "$PVP_NODE_PID" "$WORK/pvp-node.log" || return 1
    fi
    sleep 1
  done
  pvp_fail "missing PvP node event: $1"
}

pvp_world_ready() {
  local boot_started=$SECONDS pvp_url="${ADMIN_URL%/*}/$PVP_DATABASE"
  echo "CREATE DATABASE $PVP_DATABASE" | psql_admin postgres
  OTERYN_GAME_MIGRATION_DATABASE_URL="$pvp_url" "$BASE/bin/oteryn-game-migrate"
  echo "GRANT CONNECT ON DATABASE $PVP_DATABASE TO nb_control, nb_runtime" | psql_admin "$PVP_DATABASE"
  install_owned root:root -d -m 0755 "$PVP_BASE" "$PVP_BASE/state" "$PVP_BASE/fence-parent" "$PVP_BASE/node"
  install_owned root:root -d -m 0700 "$PVP_BASE/ops"
  install_owned "$SERVICE_UID" -d -m 0700 "$PVP_BASE/fence-parent/fence" "$PVP_BASE/run"
  install_owned "$SERVICE_UID" -d -m 0700 "$PVP_BASE/node/secrets"
  stage_chat_relay_keys "$PVP_BASE/node/secrets"
  sed -e "s|^state_directory = .*|state_directory = \"$PVP_BASE/state\"|" \
    -e "s|^database = .*|database = \"$PVP_DATABASE\"|" \
    -e "s|^keys_file = \"$BASE/node/secrets/chat-relay.keys\"$|keys_file = \"$PVP_BASE/node/secrets/chat-relay.keys\"|" \
    -e "s|^fence_directory = .*|fence_directory = \"$PVP_BASE/fence-parent/fence\"|" \
    "$WORK/ops.toml" > "$WORK/pvp-ops.toml"
  install_owned root -m 0600 "$WORK/pvp-ops.toml" "$PVP_BASE/ops/ops.toml"
  pvp_ops authorization issue --file launch-pvp.json --binding node-boot-pvp
  # The existing World's launch-a configuration with this World's scope, port, store and paths.
  sed -e "s|^address = .*|address = \"127.0.0.1:$PVP_GAME_PORT\"|" \
    -e "s|^world_id = .*|world_id = \"$PVP_WORLD_ID\"|" \
    -e "s|^channel_id = .*|channel_id = \"$PVP_CHANNEL_ID\"|" \
    -e "s|^database = .*|database = \"$PVP_DATABASE\"|" \
    -e "s|^fence_directory = .*|fence_directory = \"$PVP_BASE/fence-parent/fence\"|" \
    -e "s|^socket_path = .*|socket_path = \"$PVP_BASE/run/control.sock\"|" \
    -e "s|^authorization_file = .*|authorization_file = \"$PVP_BASE/state/launch-pvp.json\"|" \
    -e "s|^s2_authorization_file = .*|s2_authorization_file = \"$PVP_BASE/state/s2-fresh-store.json\"|" \
    -e "s|^epoch_fence_file = \"$BASE/run/lcfa-epoch-fence\"$|epoch_fence_file = \"$PVP_BASE/run/lcfa-epoch-fence\"|" \
    -e '/^\[platform\.runtime_status\]$/,/^$/{ /^$/!d; }' \
    "$WORK/node.toml" > "$WORK/pvp-node.toml"
  # Platform's testing assignment reporter is authorized only for the baseline
  # scope. PvP uses Game's scoped assignment and its own LCFA epoch fence.
  printf '0\n' | install_owned "$SERVICE_UID" -m 0600 /dev/stdin "$PVP_BASE/run/lcfa-epoch-fence"
  local line
  for line in "address = \"127.0.0.1:$PVP_GAME_PORT\"" "world_id = \"$PVP_WORLD_ID\"" "channel_id = \"$PVP_CHANNEL_ID\"" \
    "database = \"$PVP_DATABASE\"" "socket_path = \"$PVP_BASE/run/control.sock\"" "[world_bundle]"; do
    grep -qxF "$line" "$WORK/pvp-node.toml" || fail "PvP node configuration lacks: $line"
  done
  install_owned root -m 0644 "$WORK/pvp-node.toml" "$PVP_BASE/node/node.toml"
  pvp_ops s2 issue --node-config "$PVP_BASE/node/node.toml" --file s2-fresh-store.json --namespace node-boot-pvp --authorization disposable-qualification
  pvp_ops character fresh-store --request fresh-store.json
  pvp_ops character interpretation --profile "${INTERPRETATION[0]}" --ruleset "${INTERPRETATION[1]}" --content "${INTERPRETATION[2]}" --starter "${INTERPRETATION[3]}"
  launch_node PVP_NODE_PID "$PVP_BASE/node/node.toml" "$WORK/pvp-node.log"
  remember PVP_NODE_PID "$PVP_NODE_PID"
  pvp_await_log awaiting_assignment 120
  local node revision
  node="$(node_field "$WORK/pvp-node.log" node_id)"; revision="$(node_field "$WORK/pvp-node.log" registration_revision)"
  psql_admin "$PVP_DATABASE" <<SQL
INSERT INTO game_control_scope_grants SELECT 'nb_control', '$PVP_WORLD_ID', '$PVP_CHANNEL_ID', op FROM unnest(ARRAY[1,2,3,4]::smallint[]) op;
INSERT INTO game_control_field_policy_grants VALUES ('nb_control', '$PVP_WORLD_ID', 'policy-s3b-1');
SQL
  # Open PvP (world_type=2) under the same readiness revision; the granted login inserts it.
  docker exec -i -e PGPASSWORD="$CONTROL_PASSWORD" "$PG_CONTAINER" \
    psql -v ON_ERROR_STOP=1 -qAt -h 127.0.0.1 -U nb_control -d "$PVP_DATABASE" <<SQL
INSERT INTO game_spell_field_world_policies (world_id, world_policy_revision, world_type, protection_level, in_fight_ms, source_pin, control_role, decision_identity)
VALUES ('$PVP_WORLD_ID', 'policy-s3b-1', 2, 8, 60000, '99902524e052f37574194466c2949c576e4ab269', session_user, 'node-boot-qualification');
SQL
  [[ "$(echo "SELECT world_type FROM game_spell_field_world_policies WHERE world_id='$PVP_WORLD_ID'" | psql_admin "$PVP_DATABASE")" == 2 ]] || fail "PvP World policy is not Open PvP"
  pvp_ops content activate --request content-1.json --world "$PVP_WORLD_ID" --channel "$PVP_CHANNEL_ID" --sequence 1 --previous empty
  retire_seasonal_raid "$PVP_DATABASE" "$PVP_WORLD_ID" || return 1
  pvp_ops assignment assign --request assign-pvp.json --world "$PVP_WORLD_ID" --channel "$PVP_CHANNEL_ID" --node-id "$node" --revision "$revision"
  pvp_await_log "event=content_activated .*activation_sequence=1 " "$NODE_ACTIVATION_WAIT_SECONDS" || return 1
  local ready_deadline=$((SECONDS + NODE_ACTIVATION_WAIT_SECONDS))
  pvp_await_log "event=readiness .*ready=true" "$NODE_ACTIVATION_WAIT_SECONDS" || return 1
  assert_ready_activation "$WORK/pvp-node.log" "$PVP_DATABASE" "$PVP_WORLD_ID" "$PVP_CHANNEL_ID" "$ready_deadline" "$PVP_NODE_PID" || return 1
  local bound_address
  bound_address="$(sed -nE 's/.* event=listener_bound (trace=[^ ]+ )?detail="address=([^"]+)"$/\2/p' "$WORK/pvp-node.log" | tail -n 1)"
  if [[ ! "$bound_address" =~ ^127\.0\.0\.1:([1-9][0-9]{3,4})$ ]] || (( BASH_REMATCH[1] > 65535 )); then
    fail "PvP node did not report a valid bound listener"; return 1
  fi
  PVP_GAME_PORT="${BASH_REMATCH[1]}"
  remember PVP_GAME_PORT "$PVP_GAME_PORT"
  local epoch_result
  epoch_result="$({
    echo 'PREPARE node_boot_world_epoch(UUID, UUID, TEXT, TEXT) AS'
    cat "$GAME_SOURCE/tools/qualification/node_boot/world_epoch.sql"
    printf "EXECUTE node_boot_world_epoch('%s', '%s', '%s', '%s');\n" "$PVP_WORLD_ID" "$PVP_CHANNEL_ID" "$WORLD_DIGEST" "$WORLD_DIGEST"
  } | psql_admin "$PVP_DATABASE")"
  [[ "$epoch_result" == t ]] || fail "PvP World epoch initialization"
  if [[ "$NODE_BOOT_UNPRIVILEGED" == 1 ]]; then
    [[ "$(stat -c %a "$PVP_BASE/run/control.sock")" == 600 ]] || fail "PvP control socket mode"
  else
    [[ "$(sudo stat -c '%u %a' "$PVP_BASE/run/control.sock")" == "$SERVICE_UID 600" ]] || fail "PvP control socket mode"
  fi
  [[ "$PVP_GAME_PORT" != "$NODE_BOOT_GAME_PORT" && "$PVP_NODE_PID" != "$NODE_PID" ]] || fail "PvP listener or process reused the baseline node"
  [[ "$(echo "SELECT world_type FROM game_spell_field_world_policies WHERE world_id='$WORLD_ID'" | psql_admin oteryn_node_boot)" == 1 ]] || fail "Baseline World policy is not no-PvP"
  evidence "pvp_world world_type=2 database=$PVP_DATABASE port=$PVP_GAME_PORT node=separate_process readiness=true world_epoch=0 boot_seconds=$((SECONDS - boot_started)) world=$PVP_WORLD_ID channel=$PVP_CHANNEL_ID pid=$PVP_NODE_PID baseline_port=$NODE_BOOT_GAME_PORT baseline_pid=$NODE_PID baseline_world_type=1"
}

pvp_character_bootstrap() { # the arena pair and the prepared fixtures, from real Platform intents
  local index account operation name expected="" failed=0
  node_running "$PVP_NODE_PID" "$WORK/pvp-node.log" || return 1
  for index in "${!PVP_ACCOUNT_IDS[@]}"; do
    account="${PVP_ACCOUNT_IDS[$index]}"; operation="${PVP_INTENT_OPERATIONS[$index]}"; name="${PVP_INTENT_NAMES[$index]}"
    if ! timeout --kill-after=5s 60s python3 "$GAME_SOURCE/tools/qualification/game_platform/composition.py" bootstrap \
      "$WORK" "$account" "$PVP_WORLD_ID" "$operation" "${INTERPRETATION[@]}" "$name" "${PVP_VOCATIONS[$index]}"; then
      echo "platform intent issue failed for PvP operation $operation"
      failed=1
      continue
    fi
    # Exit 7 is an ambiguous outcome: the tool asks for the same operation id again, which the
    # exact retry below does. That retry still has to succeed.
    pvp_ops_within 60 character bootstrap --socket "$PVP_BASE/run/control.sock" --operation-id "$operation" \
      || { [[ $? == 7 ]] && evidence "bootstrap_outcome=ambiguous retry=same_operation_id"; } \
      || { failed=1; continue; }
    settled pvp_ops_within 60 character bootstrap --socket "$PVP_BASE/run/control.sock" --operation-id "$operation" || failed=1
  done
  [[ $failed == 0 ]] || pvp_fail "PvP Character bootstrap"
  [[ "$(echo "SELECT count(*) FROM game_character_roots WHERE world_id='$PVP_WORLD_ID'" | psql_admin "$PVP_DATABASE")" == "${#PVP_ACCOUNT_IDS[@]}" ]] || fail "PvP World Characters"
  local births
  births="$(psql_admin "$PVP_DATABASE" <<SQL
SELECT r.creation_vocation, r.starter_template_revision, p.projection_revision
FROM game_character_roots r
JOIN game_character_account_projections p USING (account_id)
WHERE r.world_id = '$PVP_WORLD_ID'
ORDER BY r.account_id;
SQL
)"
  # The Account ids ascend in declaration order.
  for index in "${!PVP_VOCATIONS[@]}"; do
    expected+="${expected:+$'\n'}${PVP_VOCATIONS[$index],,}|${INTERPRETATION[3]}|1"
  done
  [[ "$births" == "$expected" ]] || pvp_fail "PvP bootstrap vocation, starter or account projection readback"
  # MP01 fights in Thais. Seed the victim's hometown before first admission
  # so the real death/respawn flow returns within walking range of the fight.
  local victim_town
  victim_town="$(psql_admin "$PVP_DATABASE" <<SQL
INSERT INTO game_character_home_towns (character_id, town_id)
SELECT character_id, 8 FROM game_character_roots
WHERE world_id = '$PVP_WORLD_ID' AND account_id = '${PVP_ACCOUNT_IDS[1]}'
ON CONFLICT (character_id) DO NOTHING;
SELECT h.town_id FROM game_character_home_towns h JOIN game_character_roots r USING (character_id)
WHERE r.world_id = '$PVP_WORLD_ID' AND r.account_id = '${PVP_ACCOUNT_IDS[1]}';
SQL
)"
  [[ "$victim_town" == 8 ]] || pvp_fail "PvP victim Thais hometown readback"
  seed_mainland_home "$PVP_DATABASE" "$PVP_WORLD_ID" || pvp_fail "PvP mainland home town seed"
  evidence "pvp_characters=${#PVP_ACCOUNT_IDS[@]} world=$PVP_WORLD_ID source=platform_intents path=pvp_control_socket retry=idempotent contract=4 starter=${INTERPRETATION[3]} births=$(IFS=,; echo "${PVP_VOCATIONS[*],,}") projection_revision=1"
}

pvp_world_shutdown() { # the Open PvP World's node ends cleanly before the lifecycle probes
  node_running "$PVP_NODE_PID" "$WORK/pvp-node.log" || return 1
  node_signal -TERM "$PVP_NODE_PID"
  node_stopped_cleanly "$PVP_NODE_PID" || return 1
  grep -q "event=shutdown .*state=complete" "$WORK/pvp-node.log" || pvp_fail "PvP node did not shut down cleanly"
  [[ ! -e "$PVP_BASE/run/control.sock" ]] || fail "PvP socket left after graceful shutdown"
  report_holder_tag_summary "$WORK/pvp-node.log"
  evidence "pvp_world shutdown=complete socket=removed"
}
