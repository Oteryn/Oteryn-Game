#!/usr/bin/env bash
# Sourced only by node_boot's fixed-path lifecycle hook. No Platform boot copy.
set +x
IFS= read -r GAME_PLATFORM_SHA < "$(dirname -- "${BASH_SOURCE[0]}")/../platform_pin.txt"
readonly GAME_PLATFORM_SHA
GP_HARNESS_PID=''
GP_PG_CONTAINER=''
game_platform_retain_test_logs() {
  [[ -n "${NODE_BOOT_FAILURE_LOG_DIR:-}" && -n "${WORK:-}" ]] || return 0
  local log value
  local -a evidence_args=()
  for value in "$GAME_PLATFORM_SHA" "$(git -C "$GAME_SOURCE" rev-parse HEAD)" "${WORLD_DIGEST:-}"; do
    [[ -z "$value" ]] || evidence_args+=(--evidence "$value")
  done
  if [[ -n "${NODE_BOOT_SPELL_MANIFEST:-}" && -f "$NODE_BOOT_SPELL_MANIFEST" ]]; then
    value="$(sha256sum "$NODE_BOOT_SPELL_MANIFEST")"
    evidence_args+=(--evidence "${value%% *}")
  fi
  for log in portal-harness.log identity-build.log identity.log native_ticket_and_gateway_fail_closed.log native_device_rotation_replay.log native_ticket_gateway_admits.log native-entry-build.log game_platform_native_entry.log; do
    [[ -f "$WORK/$log" ]] || continue
    python3 "$GAME_SOURCE/tools/qualification/game_platform/redact.py" \
      "$WORK/$log" "$NODE_BOOT_FAILURE_LOG_DIR/$log" "${evidence_args[@]}" || return 1
  done
}
game_platform_fail() {
  game_platform_retain_test_logs || set -- "$1" diagnostic_redaction_failed
  if [[ "$2" == journey_assertion_failed && -n "${3:-}" ]]; then
    printf 'GAME_PLATFORM_EVIDENCE flow=%s expected_exit=0 observed_exit=%s\n' "$1" "$3"
    if [[ -n "${NODE_BOOT_FAILURE_LOG_DIR:-}" && -f "$NODE_BOOT_FAILURE_LOG_DIR/$1.log" ]]; then
      # The Rust journey emits a bounded reason. Read it from the redacted copy.
      sed -nE "s/^Error: \"([a-zA-Z0-9_:]{1,128})\"$/GAME_PLATFORM_EVIDENCE flow=$1 driver_reason=\1/p" \
        "$NODE_BOOT_FAILURE_LOG_DIR/$1.log" || true
    fi
  fi
  # The node-boot shard captures stdout in qualification-client.log.
  if [[ "$2" == harness_not_ready && "${NODE_BOOT_LIFECYCLE:-}" == native_reference \
    && -n "${NODE_BOOT_FAILURE_LOG_DIR:-}" && -f "$NODE_BOOT_FAILURE_LOG_DIR/portal-harness.log" ]]; then
    cat "$NODE_BOOT_FAILURE_LOG_DIR/portal-harness.log"
  fi
  if [[ -n "${GAME_PLATFORM_RESULT_FILE:-}" ]]; then
    printf 'GAME_PLATFORM_RESULT=FAIL flow=%s reason=%s\n' "$1" "$2" > "$GAME_PLATFORM_RESULT_FILE"
  else
    printf 'GAME_PLATFORM_RESULT=FAIL flow=%s reason=%s\n' "$1" "$2"
  fi
  exit 1
}
game_platform_validate() {
  [[ "$(git -C "${PLATFORM_SOURCE:-}" rev-parse HEAD 2>/dev/null)" == "$GAME_PLATFORM_SHA" ]] \
    || game_platform_fail preflight wrong_platform_sha
  [[ -n "${GAME_PLATFORM_RESULT_FILE:-}" && "${NODE_BOOT_WORLD:-1}" == 1 \
    && "${NODE_BOOT_SPELLS:-0}" == 0 && "${NODE_BOOT_KEEP_STACK:-0}" == 0 \
    && "${NODE_BOOT_REUSE_STACK:-0}" == 0 ]] || game_platform_fail preflight unsupported_lifecycle_mode
}
game_platform_cleanup() {
  if [[ -n "$GP_HARNESS_PID" ]]; then
    kill -TERM -- "-$GP_HARNESS_PID" 2>/dev/null || true
    local deadline=$((SECONDS + 15))
    while kill -0 "$GP_HARNESS_PID" 2>/dev/null && (( SECONDS < deadline )); do sleep 0.2; done
    kill -KILL -- "-$GP_HARNESS_PID" 2>/dev/null || true
    wait "$GP_HARNESS_PID" 2>/dev/null || true
  fi
  # Also covers unexpected exits/timeouts before an explicit fail call.
  game_platform_retain_test_logs || true
  # Preserve private logs before node_boot removes its work directory.
  if [[ -n "${NODE_BOOT_FAILURE_LOG_DIR:-}" ]]; then
    [[ ! -f "$node_log" ]] || cp "$node_log" "$NODE_BOOT_FAILURE_LOG_DIR/node.log"
  fi
  [[ -z "$GP_PG_CONTAINER" ]] || docker rm --force --volumes "$GP_PG_CONTAINER" >/dev/null 2>&1 || true
}
game_platform_binary() {
  if [[ -n "${GAME_PLATFORM_PREBUILT_DIR:-}" ]]; then
    python3 "$GAME_SOURCE/tools/qualification/node_boot/prebuilt.py" verify platform \
      "$GAME_PLATFORM_PREBUILT_DIR" --platform-source "$PLATFORM_SOURCE" \
      || game_platform_fail preflight invalid_prebuilt_platform
    python3 - "$GAME_PLATFORM_PREBUILT_DIR/platform/oteryn-portal" > "$WORK/portal-meta.json" <<'PY'
import json, pathlib, sys
print(json.dumps({"executable": str(pathlib.Path(sys.argv[1]).resolve(strict=True))}))
PY
  else
    cargo +1.100.0 build --locked --manifest-path "$PLATFORM_SOURCE/portal-rs/Cargo.toml" -p oteryn-portal > "$WORK/portal-build.log" 2>&1 \
      || game_platform_fail platform binary_build_failed
    cargo +1.100.0 metadata --manifest-path "$PLATFORM_SOURCE/portal-rs/Cargo.toml" --no-deps --format-version 1 > "$WORK/portal-meta.json"
  fi
}
game_platform_start() {
  local password port deadline ready=0
  # A shared producer supplies bytes only; every consumer still starts and seeds
  # its own PostgreSQL, identities, roles, services and ephemeral keys below.
  game_platform_binary
  password="$(openssl rand -hex 32)"
  port="${GAME_PLATFORM_PLATFORM_PG_PORT:-15436}"
  [[ "$port" =~ ^[1-9][0-9]{3,4}$ && "$port" -le 65535 && "$port" != "$PG_PORT" ]] \
    || game_platform_fail preflight invalid_platform_pg_port
  GP_PG_CONTAINER="$WP5_PROJECT-portal-postgres"
  docker run --detach --name "$GP_PG_CONTAINER" --publish "127.0.0.1:$port:5432" \
    --env POSTGRES_USER=game_platform_admin --env POSTGRES_PASSWORD="$password" \
    --env POSTGRES_DB=postgres "$PG_IMAGE" >/dev/null
  deadline=$((SECONDS + 60))
  until docker exec "$GP_PG_CONTAINER" pg_isready -h 127.0.0.1 -U game_platform_admin >/dev/null 2>&1; do
    (( SECONDS < deadline )) || game_platform_fail platform postgres_readiness_timeout
    sleep 0.2
  done
  [[ "$(docker exec "$GP_PG_CONTAINER" psql -U game_platform_admin -d postgres -qAt -c 'SHOW server_version_num')" == 180006 ]] \
    || game_platform_fail platform wrong_postgres_version
  export PORTAL_E2E_ADMIN_DATABASE_URL="postgresql://game_platform_admin:$password@127.0.0.1:$port/postgres"
  export PORTAL_E2E_OUT="$WORK/portal"
  # The harness intentionally forwards only test.env names. A private exec-only
  # launcher supplies identity/OAuth configuration absent from that whitelist;
  # every migrate/seed/serve/worker/gateway invocation is the real built binary.
  local prepare_code=0
  local -a reference_accounts=()
  if [[ "${NODE_BOOT_LIFECYCLE:-}" == native_reference && "$NODE_BOOT_WORLD" == 1 ]]; then
    reference_accounts=("$PACKET_ACCOUNT_ID" "$SECOND_PACKET_ACCOUNT_ID")
  elif [[ "${NODE_BOOT_LIFECYCLE:-}" == game_platform ]]; then
    reference_accounts=("$PACKET_ACCOUNT_ID")
  fi
  python3 "$GAME_SOURCE/tools/qualification/game_platform/prepare.py" "$WORK" "$ACCOUNT_ID" "$SECOND_ACCOUNT_ID" \
    "$WORLD_ID" "$CHANNEL_ID" "$FRESH_PUBLIC_HEX" "$RECOVERY_PUBLIC_HEX" "$FRESH_KEY_ID" "$RECOVERY_KEY_ID" "${reference_accounts[@]}" \
    || prepare_code=$?
  [[ "$prepare_code" != 3 ]] || game_platform_fail platform real_portal_binary_missing
  [[ "$prepare_code" == 0 ]] || game_platform_fail platform configuration_failed
  export PORTAL_E2E_BINARY="$WORK/portal-exec"
  export PORTAL_E2E_HTTP_PORT="${GAME_PLATFORM_HTTP_PORT:-18080}"
  export PORTAL_E2E_INTERNAL_PORT="${GAME_PLATFORM_INTERNAL_PORT:-18543}"
  export PORTAL_E2E_ADMISSION_PORT="${GAME_PLATFORM_ADMISSION_PORT:-18091}"
  export PORTAL_E2E_GATEWAY_PORT="${GAME_PLATFORM_GATEWAY_PORT:-18090}"
  export OTERYN_PUBLIC_ORIGIN="http://127.0.0.1:$PORTAL_E2E_HTTP_PORT"
  export PORTAL_E2E_NATIVE_SCOPES="[\"$WORLD_ID/$CHANNEL_ID\"]"
  # The pinned portal refuses Store delivery and restore notices together.
  # Keep Store delivery available for node-boot journeys.
  PORTAL_GAME_RESTORE_NOTICE_ENABLED=false \
    setsid bash "$PLATFORM_SOURCE/portal-rs/e2e/start.sh" --seed-plan "$WORK/seed-plan.json" \
    > "$WORK/portal-report.json" 2> "$WORK/portal-harness.log" &
  GP_HARNESS_PID=$!
  deadline=$((SECONDS + 180))
  while kill -0 "$GP_HARNESS_PID" 2>/dev/null; do
    if python3 "$GAME_SOURCE/tools/qualification/game_platform/report.py" "$WORK/portal-report.json" "$WORK" >/dev/null 2>&1; then
      ready=1; break
    fi
    (( SECONDS < deadline )) || break
    sleep 0.2
  done
  [[ "$ready" == 1 ]] || game_platform_fail platform harness_not_ready
  python3 "$GAME_SOURCE/tools/qualification/game_platform/route_check.py" "$WORK" \
    || game_platform_fail platform route_seed_conflict_failed
  evidence "flow=route_seed result=pass revision_format=1 idempotent=1 conflict_exit=2"
  # node_boot's unassigned identity phase needs only NativeEvidence credentials.
  # Do not combine the harness's other fifteen purpose identities with this leaf.
  cp "$PORTAL_E2E_OUT/certs/ca.pem" "$WP5_PKI/server-ca.crt"
  cp "$PORTAL_E2E_OUT/certs/clients/native-evidence.pem" "$WP5_PKI/client.crt"
  cp "$PORTAL_E2E_OUT/certs/clients/native-evidence.key" "$WP5_PKI/client.key"
  WP5_PORT="$PORTAL_E2E_INTERNAL_PORT"
  WP5_SERVER_NAME=localhost
  WP5_SOURCE_AUTHORITY=oteryn-platform-e2e
  WP5_ROUTE_REVISION="$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["seed"]["route"]["routeRevision"])' "$WORK/portal-report.json")"
  evidence "platform_roles=migrate,serve,worker,gateway platform_pg=18.6 game_pg=18.6 separate_database_roles=1 clients=16"
}
game_platform_config() {
  local -a mode=()
  [[ "${NODE_BOOT_UNPRIVILEGED:-0}" != 1 ]] || mode=(--unprivileged)
  python3 "$GAME_SOURCE/tools/qualification/game_platform/composition.py" configure \
    "$WORK" "$1" "$BASE" "$SERVICE_UID" "${mode[@]}"
}
game_platform_wait_for_login_window() {
  local database
  database="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["database"])' "$WORK/portal-report.json")" \
    || return 1
  # The earlier identity journeys share Platform's 20-per-minute login/OAuth
  # source budget with device replay. Let that window expire on Platform's clock.
  timeout --kill-after=1s 65s docker exec -i "$GP_PG_CONTAINER" \
    psql -X -v ON_ERROR_STOP=1 -qAt -U game_platform_admin -d "$database" >/dev/null <<'SQL'
SELECT pg_sleep_until(max(window_start) + interval '1 minute')
FROM web_rate_limits
WHERE limiter_name = 'identity-login-source';
SQL
}
game_platform_native_fail() {
  printf 'GAME_PLATFORM_EVIDENCE flow=native_entry step=%s result=FAIL cause=%s root=%s\n' "$1" "$2" "$3"
  game_platform_fail game_platform_native_entry "$2"
}
game_platform_native_check() {
  [[ "$2" == "$3" ]] || game_platform_native_fail "$1" "$4" "$5"
  printf 'GAME_PLATFORM_EVIDENCE flow=native_entry step=%s result=PASS cause=none root=none\n' "$1"
}
game_platform_native_platform_sql() {
  local database="$1"; shift
  timeout --kill-after=1s 5s docker exec -i "$GP_PG_CONTAINER" \
    psql -X -v ON_ERROR_STOP=1 -qAt -U game_platform_admin -d "$database" "$@"
}
game_platform_native_entry() {
  local database character projected deadline code=0 observed
  # A already has an empty LCFA snapshot and B has a disconnected session.
  local account="$PACKET_ACCOUNT_ID" operation="${INTENT_OPERATIONS[2]}"
  local flow=game_platform_native_entry
  database="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["database"])' "$WORK/portal-report.json")" \
    || game_platform_native_fail readiness platform_database_missing platform
  observed="$(game_platform_native_platform_sql "$database" -v world="$WORLD_ID" -v channel="$CHANNEL_ID" \
    < "$GAME_SOURCE/tools/qualification/game_platform/directory_seed.sql")" \
    || game_platform_native_fail directory_seed channel_directory_seed_failed platform
  game_platform_native_check directory_seed "$observed" 1 seeded_channel_missing platform
  python3 "$GAME_SOURCE/tools/qualification/game_platform/composition.py" bootstrap \
    "$WORK" "$account" "$WORLD_ID" "$operation" "${INTERPRETATION[@]}" "${INTENT_NAMES[2]}" \
    || game_platform_native_fail bootstrap intent_issue_failed platform
  ops character bootstrap --socket "$BASE/run/control.sock" --operation-id "$operation" \
    || game_platform_native_fail bootstrap operator_refused game
  character="$(psql_admin oteryn_node_boot <<SQL
SELECT character_id FROM game_character_operation_receipts
WHERE operation_id='$operation' AND account_id='$account';
SQL
)" || game_platform_native_fail bootstrap receipt_query_failed game
  [[ "$character" =~ ^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$ ]] \
    || game_platform_native_fail bootstrap owner_binding_missing game
  printf 'GAME_PLATFORM_EVIDENCE flow=native_entry step=bootstrap result=PASS cause=none root=none\n'

  game_platform_wait_for_login_window \
    || game_platform_native_fail readiness login_rate_window_wait_failed platform
  deadline=$((SECONDS + 30))
  while true; do
    projected="$(game_platform_native_platform_sql "$database" <<SQL
SELECT count(*) FROM account_characters WHERE account_id='$account'
AND character_id='$character' AND world_id='$WORLD_ID' AND availability='AVAILABLE';
SQL
)" || game_platform_native_fail readiness projection_query_failed platform
    [[ "$projected" != 1 ]] || break
    (( SECONDS < deadline )) || game_platform_native_fail readiness character_projection_timeout platform
    sleep 0.2
  done
  game_platform_native_check readiness "$projected" 1 character_projection_missing platform

  GAME_PLATFORM_WORK="$WORK" GAME_PLATFORM_CHARACTER_ID="$character" \
    GAME_PLATFORM_SNAPSHOT_GAME_CONTAINER="$PG_CONTAINER" GAME_PLATFORM_SNAPSHOT_PLATFORM_CONTAINER="$GP_PG_CONTAINER" \
    GAME_PLATFORM_SNAPSHOT_ACCOUNT="$account" \
    GAME_PLATFORM_GAMEPLAY_CERT="$WP5_PKI/gameplay.crt" LOCALAPPDATA="$WORK/native-entry" \
    XDG_CONFIG_HOME="$WORK/native-entry" \
    timeout --kill-after=1s 150s cargo run --locked -p oteryn-client --example game_platform_native_entry \
    > "$WORK/$flow.log" 2>&1 || code=$?
  sed -nE \
    -e '/^GAME_PLATFORM_EVIDENCE flow=native_entry step=[a-z_]+ result=(PASS|FAIL) cause=[a-z_]+ root=[a-z_]+$/p' \
    -e '/^GAME_PLATFORM_EVIDENCE flow=native_entry step=inventory_currency result=PASS cause=none root=none checkpoint=(first_admission|relogin)$/p' \
    -e '/^GAME_PLATFORM_EVIDENCE flow=native_entry step=inventory_currency result=FAIL cause=(assertion|snapshot_failed) root=(first_admission|relogin)\/inventory-currency-(drift|snapshot)$/p' \
    -e '/^GAME_PLATFORM_EVIDENCE flow=native_entry step=inventory_currency_diff result=FAIL cause=assertion root=relogin\/inventory-currency-drift detail=\{.*\}$/p' "$WORK/$flow.log"
  if (( code != 0 )); then
    local cause=native_driver_exit
    [[ "$code" != 124 && "$code" != 137 ]] || cause=native_driver_timeout
    game_platform_native_fail driver "$cause" harness
  fi

  # Independent readbacks bind both fresh tickets and their Gateway attempts to
  # the seeded account. Never read or print a ticket, response body or grant.
  observed="$(game_platform_native_platform_sql "$database" <<SQL
SELECT count(*) FROM game_login_tickets WHERE account_id='$account'
AND audience='oteryn-native-game-gateway' AND used_at IS NOT NULL;
SQL
)" || game_platform_native_fail ticket ticket_query_failed platform
  game_platform_native_check ticket "$observed" 2 expected_two_consumed_tickets platform
  observed="$(game_platform_native_platform_sql "$database" <<SQL
SELECT count(*) FROM native_admissions a JOIN game_login_tickets t USING (ticket_hash)
WHERE a.account_id='$account' AND t.account_id=a.account_id
AND t.attempt_ref=a.attempt_ref AND t.used_at IS NOT NULL;
SQL
)" || game_platform_native_fail gateway gateway_query_failed platform
  game_platform_native_check gateway "$observed" 2 expected_two_bound_gateway_attempts platform
  observed="$(psql_admin oteryn_node_boot <<SQL
SELECT count(DISTINCT game_session_id) FROM game_durability_fresh_admission_receipts
WHERE account_id='$account' AND character_id='$character' AND world_id='$WORLD_ID'
AND channel_id='$CHANNEL_ID' AND connection_generation=1;
SQL
)" || game_platform_native_fail game_receipts admission_receipt_query_failed game
  game_platform_native_check game_receipts "$observed" 2 expected_two_fresh_game_sessions game
  kill -0 "$NODE_PID" 2>/dev/null \
    || game_platform_native_fail node_alive node_exited_during_native_entry game
}
game_platform_identity() {
  result=NODE_BOOT_IDENTITY_ONLY
  ACTIVE_STAGE=web_identity
  # Compile before the node's bounded assignment wait and journey budget begin.
  cargo test --locked -p oteryn-security-auth-tests --test web_identity_pkce_isolation \
    --test native_ticket_and_gateway_fail_closed --test native_device_rotation_replay --no-run \
    > "$WORK/identity-build.log" 2>&1 || game_platform_fail web_identity driver_build_failed
  cargo build --locked -p oteryn-client --example game_platform_native_entry \
    > "$WORK/native-entry-build.log" 2>&1 \
    || game_platform_native_fail build native_driver_build_failed harness
  stage operator_setup -- operator_setup
  [[ ${STATUS[operator_setup]} == PASS ]] || game_platform_fail game operator_setup_failed
  local boot_started=$SECONDS
  start_node
  remember NODE_PID "$NODE_PID"
  await_log awaiting_assignment 120
  evidence "game_platform_provenance game=$(git rev-parse HEAD) platform=$GAME_PLATFORM_SHA game_pg=18.6 platform_pg=18.6 bundle=$WORLD_DIGEST"
  GAME_PLATFORM_INPUT="$WORK/identity.json" GAME_PLATFORM_REPORT="$WORK/portal-report.json" \
    GAME_PLATFORM_GAME_DATABASE_URL="$ADMIN_URL" \
    timeout --kill-after=1s 60s cargo test --locked -p oteryn-security-auth-tests --test web_identity_pkce_isolation \
      web_identity_pkce_isolation -- --exact --nocapture > "$WORK/identity.log" 2>&1 \
    || game_platform_fail web_identity journey_assertion_failed
  kill -0 "$NODE_PID" 2>/dev/null || game_platform_fail game node_exited_during_identity
  grep -Fx 'NODE_BOOT_EVIDENCE flow=web_identity result=pass account_isolation=1' "$WORK/identity.log" \
    || game_platform_fail web_identity evidence_missing
  local target budget
  for target in native_ticket_and_gateway_fail_closed native_device_rotation_replay; do
    ACTIVE_STAGE="$target"
    budget=60
    if [[ "$target" == native_device_rotation_replay ]]; then
      game_platform_wait_for_login_window || game_platform_fail "$target" login_rate_window_wait_failed
      budget=120
    fi
    GAME_PLATFORM_INPUT="$WORK/identity.json" GAME_PLATFORM_REPORT="$WORK/portal-report.json" \
      GAME_PLATFORM_GAME_DATABASE_URL="$ADMIN_URL" LOCALAPPDATA="$WORK/native-client" \
      XDG_CONFIG_HOME="$WORK/native-client" \
      timeout --kill-after=1s "${budget}s" cargo test --locked -p oteryn-security-auth-tests --test "$target" \
        "$target" -- --exact --nocapture > "$WORK/$target.log" 2>&1 \
      || game_platform_fail "$target" journey_assertion_failed "$?"
    kill -0 "$NODE_PID" 2>/dev/null || game_platform_fail game node_exited_during_native
    if [[ "$target" == native_ticket_and_gateway_fail_closed ]]; then
      grep -Fx 'NODE_BOOT_EVIDENCE flow=native_ticket_gateway result=fail_closed game_admissions=0' "$WORK/$target.log" \
        || game_platform_fail "$target" evidence_missing
    else
      grep -E '^NODE_BOOT_EVIDENCE flow=native_device_rotation result=pass rotations=[1-9][0-9]* replay_refused=1 signout_offline=1$' "$WORK/$target.log" \
        || game_platform_fail "$target" evidence_missing
    fi
  done
  # Real owner-issued deployment grants follow every zero-admission negative.
  ACTIVE_STAGE=deployment_administration
  stage node_assigned_ready operator_setup -- node_complete_assignment "$boot_started"
  [[ ${STATUS[node_assigned_ready]} == PASS ]] || game_platform_fail game assignment_or_readiness_failed
  # stage runs in a subshell; recover the actual registered process, never start a substitute.
  # shellcheck source=/dev/null
  NODE_PID="$(source "$VARS"; printf '%s' "$NODE_PID")"
  ACTIVE_STAGE=character_bootstrap
  python3 "$GAME_SOURCE/tools/qualification/game_platform/composition.py" bootstrap "$WORK" "$SECOND_ACCOUNT_ID" "$WORLD_ID" "${INTENT_OPERATIONS[1]}" "${INTERPRETATION[@]}" \
    || game_platform_fail character_bootstrap intent_issue_failed
  ops character bootstrap --socket "$BASE/run/control.sock" --operation-id "${INTENT_OPERATIONS[1]}" \
    || game_platform_fail character_bootstrap operator_refused
  ops character bootstrap --socket "$BASE/run/control.sock" --operation-id "${INTENT_OPERATIONS[1]}" \
    || game_platform_fail character_bootstrap replay_refused
  local character
  character="$(echo "SELECT character_id FROM game_character_operation_receipts WHERE operation_id='${INTENT_OPERATIONS[1]}' AND account_id='$SECOND_ACCOUNT_ID'" | psql_admin oteryn_node_boot)"
  [[ "$character" =~ ^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$ ]] \
    || game_platform_fail character_bootstrap owner_binding_missing
  ACTIVE_STAGE=native_ticket_gateway_admits
  GAME_PLATFORM_INPUT="$WORK/identity.json" GAME_PLATFORM_REPORT="$WORK/portal-report.json" \
    GAME_PLATFORM_GAME_DATABASE_URL="$ADMIN_URL" GAME_PLATFORM_CHARACTER_ID="$character" \
    GAME_PLATFORM_GAMEPLAY_CERT="$WP5_PKI/gameplay.crt" \
    timeout --kill-after=1s 60s cargo test --locked -p oteryn-security-auth-tests --test native_ticket_and_gateway_fail_closed \
      native_ticket_gateway_admits -- --exact --nocapture > "$WORK/native_ticket_gateway_admits.log" 2>&1 \
    || game_platform_fail native_ticket_gateway_admits journey_assertion_failed "$?"
  kill -0 "$NODE_PID" 2>/dev/null || game_platform_fail game node_exited_during_admission
  grep -Fx 'NODE_BOOT_EVIDENCE flow=native_ticket_gateway result=pass game_admissions=1 identity_character_scope=exact' "$WORK/native_ticket_gateway_admits.log" \
    || game_platform_fail native_ticket_gateway_admits evidence_missing
  ACTIVE_STAGE=game_platform_native_entry
  game_platform_native_entry
  stage graceful_shutdown node_assigned_ready -- graceful_shutdown
  [[ ${STATUS[graceful_shutdown]} == PASS ]] || game_platform_fail game shutdown_failed
  printf 'GAME_PLATFORM_RESULT=PASS\n' > "$GAME_PLATFORM_RESULT_FILE"
  result=NODE_BOOT_PASS
  exit 0
}
