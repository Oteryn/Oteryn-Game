use crate::{Database, TestResult};
use sqlx::{Connection, PgConnection};

use serde_json::{Value, json};
use sqlx::{Postgres, Transaction, types::Uuid};

#[derive(Clone, Copy)]
enum Lane {
    Attempt,
    Adm4,
    Offline,
}

#[test]
fn admin_identity_reservation_is_atomic_across_writers() -> TestResult {
    run_case("identity_matrix", None, async |connection, url| {
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *connection)
            .await?;
        let offline = format!("gpo_test_offline_{pid}");
        dynamic(
            connection,
            format!("CREATE ROLE {offline} LOGIN IN ROLE oteryn_game_offline_admin"),
        )
        .await?;
        let result = matrix(connection, url, &offline).await;
        dynamic(connection, format!("DROP ROLE {offline}")).await?;
        result
    })
}

async fn matrix(connection: &mut PgConnection, url: &str, offline: &str) -> TestResult {
    // This disposable database exercises the existing attempt entry under
    // test-only authority. The deployment installer remains withheld.
    sqlx::raw_sql(
        "ALTER TABLE admin_effect_authority DROP CONSTRAINT admin_effect_authority_revision_check,
           DROP CONSTRAINT admin_effect_authority_environment_check;
         UPDATE admin_effect_authority SET revision = 1, environment = 'test';
         INSERT INTO admin_effect_owners VALUES ('global', 'agent', 1);
         ALTER TABLE admin_world_admission DISABLE TRIGGER admin_identity_world_guard;
         INSERT INTO admin_world_admission VALUES ('00000000-0000-7000-8000-000000000010', 'open',
                                                    '00000000-0000-7000-8000-000000000011');
         ALTER TABLE admin_world_admission ENABLE TRIGGER admin_identity_world_guard;",
    )
    .execute(&mut *connection)
    .await?;

    let mut other = PgConnection::connect(url).await?;
    let mut observer = PgConnection::connect(url).await?;
    let other_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut other)
        .await?;
    for lane in [Lane::Adm4, Lane::Offline] {
        for (first_role, second_role) in [(0, 0), (1, 1), (0, 1), (1, 0)] {
            for reverse in [false, true] {
                for commit in [true, false] {
                    let shared = Uuid::now_v7();
                    let mut gpo = [Uuid::now_v7(), Uuid::now_v7()];
                    let mut peer = [Uuid::now_v7(), Uuid::now_v7()];
                    gpo[first_role] = shared;
                    peer[second_role] = shared;
                    if matches!(lane, Lane::Offline) {
                        peer = [shared, shared];
                    }
                    let (winner, losing) = if reverse {
                        ((lane, peer), (Lane::Attempt, gpo))
                    } else {
                        ((Lane::Attempt, gpo), (lane, peer))
                    };
                    let mut winning_tx = connection.begin().await?;
                    assert!(write(&mut winning_tx, winner, offline).await?);
                    let mut losing_tx = other.begin().await?;
                    let finish_winner = async {
                        tokio::time::timeout(std::time::Duration::from_secs(10), async {
                            loop {
                                let blocked: bool = sqlx::query_scalar(
                                    "SELECT cardinality(pg_blocking_pids($1)) > 0",
                                )
                                .bind(other_pid)
                                .fetch_one(&mut observer)
                                .await?;
                                if blocked {
                                    return Ok::<_, sqlx::Error>(());
                                }
                                tokio::task::yield_now().await;
                            }
                        })
                        .await??;
                        if commit {
                            winning_tx.commit().await?;
                        } else {
                            winning_tx.rollback().await?;
                        }
                        Ok::<_, Box<dyn std::error::Error>>(())
                    };
                    let (finished, accepted) =
                        tokio::join!(finish_winner, write(&mut losing_tx, losing, offline),);
                    finished?;
                    assert_eq!(accepted?, !commit);
                    if commit {
                        losing_tx.rollback().await?;
                    } else {
                        losing_tx.commit().await?;
                    }
                    let kept = if commit { winner.1 } else { losing.1 };
                    let observed: Vec<Uuid> = sqlx::query_scalar(
                        "SELECT id FROM admin_identity_registry WHERE id = ANY($1) ORDER BY id",
                    )
                    .bind([gpo[0], gpo[1], peer[0], peer[1]].as_slice())
                    .fetch_all(&mut *connection)
                    .await?;
                    let mut expected = kept.to_vec();
                    expected.sort_unstable();
                    expected.dedup();
                    assert_eq!(observed, expected);
                    let retained: (bool, bool, bool) = sqlx::query_as(
                        "SELECT EXISTS(SELECT FROM admin_effect_attempts WHERE request_id = $1),
                                EXISTS(SELECT FROM admin_result_delivery WHERE request_id = $1 AND request->>'kind' = 'command'),
                                EXISTS(SELECT FROM admin_command_claims WHERE request_id = $1 AND operation_id = $2)",
                    )
                    .bind(gpo[1])
                    .bind(gpo[0])
                    .fetch_one(&mut *connection)
                    .await?;
                    assert_eq!(
                        retained,
                        (
                            matches!(if commit { winner.0 } else { losing.0 }, Lane::Attempt),
                            false,
                            false
                        )
                    );
                }
            }
        }
    }

    let logical = Uuid::now_v7();
    let first = Uuid::now_v7();
    let retry = Uuid::now_v7();
    let mut tx = connection.begin().await?;
    set_principal(&mut tx, "oteryn_game_admin_agent").await?;
    let first_request = request(Lane::Adm4, [logical, first])?;
    let mut retry_request = first_request.clone();
    retry_request["request_id"] = json!(retry);
    sign(&mut retry_request)?;
    for envelope in [&first_request, &retry_request, &first_request] {
        let recorded = admin_journal(&mut tx, envelope).await?;
        assert_eq!(recorded, 1);
    }
    tx.commit().await?;
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM admin_identity_registry WHERE logical_id = $1 AND role = 'delivery'",
    )
    .bind(logical)
    .fetch_one(&mut *connection)
    .await?;
    assert_eq!(count, 2);
    bypasses(connection, offline, &first_request).await
}

async fn write(
    tx: &mut Transaction<'_, Postgres>,
    (lane, ids): (Lane, [Uuid; 2]),
    offline: &str,
) -> TestResult<bool> {
    let principal = if matches!(lane, Lane::Offline) {
        offline
    } else {
        "oteryn_game_admin_agent"
    };
    set_principal(tx, principal).await?;
    let result = match lane {
        Lane::Attempt => {
            let envelope = request(lane, ids)?;
            let typed = serde_json::from_value(envelope.clone())?;
            let digest = oteryn_admin_contracts::effect_command_digest(&typed)
                .map_err(|error| error.to_string())?;
            let decision: String =
                sqlx::query_scalar("SELECT game_admin_register_effect_attempt($1, $2, 'agent', 1)")
                    .bind(&envelope)
                    .bind(digest)
                    .fetch_one(&mut **tx)
                    .await?;
            return match decision.as_str() {
                "registered" => Ok(true),
                "conflict" => Ok(false),
                _ => Err(format!("unexpected registration decision {decision}").into()),
            };
        }
        Lane::Adm4 => {
            let envelope = request(lane, ids)?;
            match admin_journal(tx, &envelope).await {
                Ok(1) => {
                    sqlx::query("INSERT INTO admin_idempotency VALUES ($1, 'binding', $2)")
                        .bind(ids[0])
                        .bind(json!({
                            "request_id": ids[1], "admin_operation_id": ids[0], "agent_id": "agent",
                            "status": "succeeded", "result": {}, "game_ledger_id": Uuid::now_v7(),
                            "signature": "A".repeat(86)
                        }))
                        .execute(&mut **tx)
                        .await
                }
                Ok(rows) => return Err(format!("unexpected journal row count {rows}").into()),
                Err(error) => Err(error),
            }
        }
        Lane::Offline => {
            let bytes = serde_json::to_vec(&json!({
                "version": 1, "operation_id": ids[0], "operator": offline,
                "world_id": "00000000-0000-7000-8000-000000000001",
                "reason": "test",
                "action": {"action": "maintenance", "enabled": true, "expected_revision": "0"}
            }))?;
            sqlx::query("SELECT game_admin_offline_request($1)")
                .bind(bytes)
                .execute(&mut **tx)
                .await
        }
    };
    match result {
        Ok(_) => Ok(true),
        Err(error) if error_code(&error).as_deref() == Some("23505") => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn request(lane: Lane, [logical, delivery]: [Uuid; 2]) -> TestResult<Value> {
    let mut envelope = json!({
        "contract": "oteryn.admin-control.v1", "admin_operation_id": logical,
        "request_id": delivery, "operation_version": 1,
        "operation": if matches!(lane, Lane::Attempt) { "world.state.set" } else { "admin.policy.get" },
        "kind": if matches!(lane, Lane::Attempt) { "command" } else { "query" },
        "target": {"world_id": null, "node_id": null, "character_id": null, "account_ref": null},
        "params": {}, "dry_run": true,
        "actor": {"admin_id": "staff", "permission": "game.ops.read", "roles": [],
                  "mfa_at": "2026-12-07T00:00:00Z", "step_up_at": null, "ip_hash": "test", "session_ref": "test"},
        "reason": null, "approvals": [], "risk_class": "R0", "nonce": "test",
        "issued_at": "2026-12-07T00:00:00Z", "expires_at": "2026-12-07T00:04:00Z",
        "signer_key_id": "fixture", "signature": ""
    });
    sign(&mut envelope)?;
    Ok(envelope)
}

fn sign(envelope: &mut Value) -> TestResult {
    let key = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
    envelope["signature"] =
        json!(oteryn_admin_contracts::sign(envelope, &key).map_err(|error| error.to_string())?);
    Ok(())
}

async fn admin_journal(
    connection: &mut PgConnection,
    envelope: &Value,
) -> Result<u64, sqlx::Error> {
    Ok(sqlx::query(
        "INSERT INTO admin_result_delivery(agent_id, owner_epoch, request_id, request, binding)
         VALUES ('agent', 1, ($1::jsonb->>'request_id')::uuid, $1, 'binding')
         ON CONFLICT (agent_id, request_id) DO UPDATE SET binding = excluded.binding",
    )
    .bind(envelope)
    .execute(connection)
    .await?
    .rows_affected())
}

async fn bypasses(connection: &mut PgConnection, offline: &str, envelope: &Value) -> TestResult {
    for (role, sql) in [
        (
            "oteryn_game_admin_agent",
            "INSERT INTO admin_identity_registry(id,role,state,provenance) VALUES(gen_random_uuid(),'logical','reserved','{}')",
        ),
        (
            "oteryn_game_admin_agent",
            "INSERT INTO admin_command_claims VALUES(gen_random_uuid(),gen_random_uuid(),'binding')",
        ),
        (
            "oteryn_game_admin_agent",
            "INSERT INTO admin_effect_attempts VALUES(gen_random_uuid(),gen_random_uuid(),'agent',1,'{}')",
        ),
        (
            "oteryn_game_admin_agent",
            "INSERT INTO admin_effect_commands VALUES(gen_random_uuid(),'platform/test','global','fake')",
        ),
        (
            "oteryn_game_admin_agent",
            "INSERT INTO admin_idempotency VALUES(gen_random_uuid(),'binding','{\"request_id\":\"00000000-0000-7000-8000-000000000001\"}')",
        ),
        (
            "oteryn_game_admin_agent",
            "UPDATE admin_result_delivery SET binding = 'rewritten'",
        ),
        (
            "oteryn_game_admin_agent",
            r#"UPDATE admin_result_delivery SET body = '{"status":"succeeded"}'"#,
        ),
        (
            "oteryn_game_runtime",
            "INSERT INTO admin_node_receipts VALUES(gen_random_uuid(),gen_random_uuid(),'binding','{}')",
        ),
        (
            "oteryn_game_runtime",
            "INSERT INTO admin_world_admission VALUES(gen_random_uuid(),'closed',gen_random_uuid())",
        ),
        (
            "oteryn_game_runtime",
            "UPDATE admin_world_admission SET state='closed', revision=gen_random_uuid()
             WHERE world_id='00000000-0000-7000-8000-000000000010'",
        ),
        (
            offline,
            "INSERT INTO admin_world_admission VALUES(gen_random_uuid(),'closed',gen_random_uuid())",
        ),
        (
            offline,
            "INSERT INTO admin_command_claims VALUES(gen_random_uuid(),gen_random_uuid(),'binding')",
        ),
    ] {
        let mut tx = connection.begin().await?;
        set_principal(&mut tx, role).await?;
        assert_denied(
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .execute(&mut *tx)
                .await,
            sql,
        )?;
        tx.rollback().await?;
    }
    sqlx::query(
        "INSERT INTO admin_world_admission VALUES(gen_random_uuid(),'open',gen_random_uuid())",
    )
    .execute(&mut *connection)
    .await
    .map_or_else(
        |error| assert_denied(Err(error), "owner without World context"),
        |_| Err("unscoped World insert succeeded".into()),
    )?;
    for role in ["oteryn_game_admin_agent", "oteryn_game_runtime"] {
        let mut tx = connection.begin().await?;
        set_principal(&mut tx, role).await?;
        let bytes =
            oteryn_admin_contracts::signed_bytes(envelope).map_err(|error| error.to_string())?;
        let result = sqlx::query(
            "INSERT INTO admin_command_ledger
                (ledger_id, request_id, admin_operation_id, operation, operation_version, params_digest,
                 canonical_request, signer_key_id, admin_id, risk_class, target, status, effects,
                 started_at, finished_at, agent_id)
             VALUES (gen_random_uuid(), ($1::jsonb->>'request_id')::uuid,
                ($1::jsonb->>'admin_operation_id')::uuid, $1->>'operation', 1, $2, $3,
                'fixture', 'staff', 'R0', $1->'target', 'succeeded', '[]', now(), now(), 'agent')",
        )
        .bind(envelope)
        .bind(oteryn_admin_contracts::digest(&envelope["params"]).map_err(|error| error.to_string())?)
        .bind(bytes)
        .execute(&mut *tx)
        .await;
        assert_denied(result, "fabricated completion for a reserved request")?;
        tx.rollback().await?;
    }
    let mut tx = connection.begin().await?;
    set_principal(&mut tx, "oteryn_game_admin_agent").await?;
    let diagnostic: Uuid = sqlx::query_scalar(
        "SELECT admin_identity_record_diagnostic('rejected','ADM_INVALID_PARAMS',$1)",
    )
    .bind(envelope)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    let (audited, owned): (bool, bool) = sqlx::query_as(
        "SELECT EXISTS(SELECT FROM admin_identity_diagnostics WHERE id=$1),
                EXISTS(SELECT FROM admin_identity_registry WHERE id=$1)",
    )
    .bind(diagnostic)
    .fetch_one(connection)
    .await?;
    assert_eq!((audited, owned), (true, false));
    Ok(())
}

fn assert_denied(
    result: Result<sqlx::postgres::PgQueryResult, sqlx::Error>,
    surface: &str,
) -> TestResult {
    match result {
        Err(error) if error_code(&error).as_deref() == Some("42501") => Ok(()),
        unexpected => {
            Err(format!("expected permission denial for {surface}, got {unexpected:?}").into())
        }
    }
}

fn error_code(error: &sqlx::Error) -> Option<std::borrow::Cow<'_, str>> {
    error
        .as_database_error()
        .and_then(sqlx::error::DatabaseError::code)
}

async fn set_principal(connection: &mut PgConnection, principal: &str) -> TestResult {
    dynamic(
        connection,
        format!("SET LOCAL SESSION AUTHORIZATION {principal}"),
    )
    .await
}

async fn dynamic(connection: &mut PgConnection, statement: String) -> TestResult {
    sqlx::query(sqlx::AssertSqlSafe(statement))
        .execute(connection)
        .await?;
    Ok(())
}

#[test]
fn admin_identity_backfill_reports_and_quarantines_ambiguity() -> TestResult {
    run_case(
        "identity_ambiguous",
        Some(3682),
        async |connection, _url| {
            seed_claims(connection, true).await?;
            migrate(connection).await?;
            let (reported, preserved): (i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM admin_identity_import_report r
                     JOIN admin_identity_registry i USING (id)
                     WHERE r.state = 'quarantined' AND i.state = r.state
                       AND jsonb_array_length(r.evidence) > 0),
                    (SELECT count(*) FROM admin_command_claims)",
            )
            .fetch_one(&mut *connection)
            .await?;
            assert_eq!((reported, preserved), (3, 2));
            let mut tx = connection.begin().await?;
            set_principal(&mut tx, "oteryn_game_admin_agent").await?;
            let decision: String = sqlx::query_scalar(
            "SELECT admin_identity_reserve(gen_random_uuid(), '00000000-0000-7000-8000-000000000003',
                                          'world.state.set', 1, sha256('intent'), sha256('envelope'))",
        )
        .fetch_one(&mut *tx).await?;
            assert_eq!(decision, "conflict");
            tx.rollback().await?;
            Ok(())
        },
    )
}

#[test]
fn admin_identity_backfill_keeps_evidence_only_occupancy() -> TestResult {
    run_case("identity_evidence", Some(3682), async |connection, _url| {
        seed_claims(connection, false).await?;
        let logical = Uuid::now_v7();
        let delivery = Uuid::now_v7();
        let envelope = request(Lane::Adm4, [logical, delivery])?;
        assert_eq!(admin_journal(connection, &envelope).await?, 1);
        migrate(connection).await?;
        let held: Vec<String> = sqlx::query_scalar(
            "SELECT role FROM admin_identity_registry
             WHERE state = 'occupied_evidence_only' AND envelope_fingerprint IS NULL
               AND claimant IS NULL AND claimant_epoch IS NULL AND admission_generation IS NULL
             ORDER BY role",
        )
        .fetch_all(&mut *connection)
        .await?;
        assert_eq!(held, ["delivery", "logical"]);
        let (state, original_claimant, epoch, generation, fingerprint): (
            String,
            String,
            i64,
            Option<i64>,
            Vec<u8>,
        ) = sqlx::query_as(
            "SELECT state, claimant, claimant_epoch, admission_generation, envelope_fingerprint
                            FROM admin_identity_registry WHERE id=$1 AND logical_id=$2",
        )
        .bind(delivery)
        .bind(logical)
        .fetch_one(&mut *connection)
        .await?;
        let fingerprint = base64::Engine::encode(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD,
            fingerprint,
        );
        assert_eq!(
            (
                state.as_str(),
                original_claimant.as_str(),
                epoch,
                generation
            ),
            ("reserved", "agent", 1, None)
        );
        assert_eq!(
            fingerprint,
            oteryn_admin_contracts::digest(&envelope).map_err(|error| error.to_string())?
        );
        let mut tx = connection.begin().await?;
        set_principal(&mut tx, "oteryn_game_admin_agent").await?;
        let (occupied, matched): (String, String) = sqlx::query_as(
            "SELECT admin_identity_reserve('00000000-0000-7000-8000-000000000001',
                         '00000000-0000-7000-8000-000000000002', 'world.state.set', 1, sha256('intent'), sha256('envelope')),
                    admin_identity_reserve($1, $2, 'admin.policy.get', 1, $3, $4)",
        )
        .bind(logical).bind(delivery)
        .bind(base64::Engine::decode(&base64::engine::general_purpose::URL_SAFE_NO_PAD,
            oteryn_admin_contracts::effect_command_digest(&serde_json::from_value(envelope)?)
                .map_err(|error| error.to_string())?)?)
        .bind(base64::Engine::decode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, fingerprint)?)
        .fetch_one(&mut *tx).await?;
        assert_eq!(
            (occupied.as_str(), matched.as_str()),
            ("conflict", "matched")
        );
        tx.rollback().await?;
        Ok(())
    })
}

#[test]
fn admin_revision_zero_sql_installer_is_withheld() -> TestResult {
    run_case("identity_installer", None, async |connection, _url| {
        let (revision, drained, sealed, has_public, inert): (i64, bool, bool, bool, bool) =
            sqlx::query_as(
                "SELECT revision, drained, sealed_at IS NOT NULL,
               EXISTS (
                   SELECT FROM pg_proc p CROSS JOIN LATERAL aclexplode(p.proacl) a
                   WHERE p.oid = 'admin_install_revision_one(text,jsonb)'::regprocedure
                     AND a.grantee = 0 AND a.privilege_type = 'EXECUTE'),
               environment IS NULL AND grants = '[]'
             FROM admin_effect_authority",
            )
            .fetch_one(&mut *connection)
            .await?;
        assert_eq!(
            (revision, drained, sealed, has_public, inert),
            (0, true, false, false, true)
        );
        let refused: bool = sqlx::query_scalar("SELECT admin_install_revision_one('test', '[]')")
            .fetch_one(&mut *connection)
            .await?;
        assert!(!refused);

        let mut tx = connection.begin().await?;
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *tx)
            .await?;
        let offline = format!("gpo_test_installer_{pid}");
        dynamic(
            &mut tx,
            format!("CREATE ROLE {offline} LOGIN IN ROLE oteryn_game_offline_admin"),
        )
        .await?;
        let executable_by: Vec<String> = sqlx::query_scalar(
            "SELECT rolname::text FROM pg_roles
             WHERE (rolname IN ($1, 'oteryn_game_control') OR pg_has_role($1, oid, 'MEMBER'))
               AND has_function_privilege(oid, 'admin_install_revision_one(text,jsonb)', 'EXECUTE')",
        )
        .bind(&offline)
        .fetch_all(&mut *tx)
        .await?;
        assert!(executable_by.is_empty(), "{executable_by:?}");
        set_principal(&mut tx, &offline).await?;
        assert_denied(
            sqlx::query("SELECT admin_install_revision_one('test', '[]')")
                .execute(&mut *tx)
                .await,
            "offline installer",
        )?;
        tx.rollback().await?;
        Ok(())
    })
}

fn run_case(
    tag: &'static str,
    through: Option<i64>,
    case: impl AsyncFnOnce(&mut PgConnection, &str) -> TestResult + Send + 'static,
) -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            crate::bestiary_postgres_harness::runtime()
                .map_err(|error| error.to_string())?
                .block_on(async {
                    let database = Database::create_at(admin, tag, through).await?;
                    let mut connection = PgConnection::connect(&database.url).await?;
                    let result = case(&mut connection, &database.url).await;
                    connection.close().await?;
                    database.cleanup().await?;
                    result
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "admin identity test thread panicked")?
        .map_err(Into::into)
}

async fn migrate(connection: &mut PgConnection) -> TestResult {
    oteryn_gameplay_durability::GAME_MIGRATOR
        .run(connection)
        .await?;
    Ok(())
}

async fn seed_claims(connection: &mut PgConnection, ambiguous: bool) -> TestResult {
    sqlx::query(
        "INSERT INTO admin_command_claims VALUES
         ('00000000-0000-7000-8000-000000000001', '00000000-0000-7000-8000-000000000002', 'legacy')",
    )
    .execute(&mut *connection)
    .await?;
    if ambiguous {
        sqlx::query(
            "INSERT INTO admin_command_claims VALUES
             ('00000000-0000-7000-8000-000000000002', '00000000-0000-7000-8000-000000000003', 'other')",
        )
        .execute(connection)
        .await?;
    }
    Ok(())
}
