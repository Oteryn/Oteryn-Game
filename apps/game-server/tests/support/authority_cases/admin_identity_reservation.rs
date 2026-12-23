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
    run_case("identity_matrix", None, matrix)
}

async fn matrix(connection: &mut PgConnection, url: &str) -> TestResult {
    let activated: bool =
        sqlx::query_scalar("SELECT game_admin_replace_effect_authority('test',1,'[]'::jsonb)")
            .fetch_one(&mut *connection)
            .await?;
    assert!(activated);
    sqlx::query("INSERT INTO admin_effect_owners VALUES ('global','agent',1)")
        .execute(&mut *connection)
        .await?;
    let database: String = sqlx::query_scalar("SELECT quote_ident(current_database())")
        .fetch_one(&mut *connection)
        .await?;
    let deployment = format!("test:{}", Uuid::now_v7());
    dynamic(connection, format!("ALTER DATABASE {database} SET oteryn.offline_deployment = '{deployment}'")).await?;
    let offline = "identity-reservation-operator";
    sqlx::query("INSERT INTO game_admin_offline_executor_actors VALUES ((session_user::regrole)::oid,$1,$2::text::name)")
        .bind(&deployment).bind(offline).execute(&mut *connection).await?;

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
                    assert!(write(&mut winning_tx, winner, offline, &deployment).await?);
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
                        tokio::join!(finish_winner, write(&mut losing_tx, losing, offline, &deployment),);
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
    Ok(())
}

async fn write(
    tx: &mut Transaction<'_, Postgres>,
    (lane, ids): (Lane, [Uuid; 2]),
    offline: &str,
    deployment: &str,
) -> TestResult<bool> {
    if !matches!(lane, Lane::Offline) {
        set_principal(tx, "oteryn_game_admin_agent").await?;
    }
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
                Ok(1) => return Ok(true),
                Ok(rows) => return Err(format!("unexpected journal row count {rows}").into()),
                Err(error) => Err(error),
            }
        }
        Lane::Offline => {
            let bytes = serde_json::to_vec(&json!({
                "version": 1, "operation_id": ids[0], "operator": offline, "deployment": deployment,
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
        Err(error) if error.as_database_error().and_then(sqlx::error::DatabaseError::code).as_deref() == Some("23505") => Ok(false),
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
        Some(4154),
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
    run_case("identity_evidence", Some(4154), async |connection, _url| {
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
        // A disconnect pending at the upgrade still replaces its own claim.
        reclaim(
            connection,
            [
                "00000000-0000-7000-8000-000000000001",
                "00000000-0000-7000-8000-000000000002",
            ],
            "legacy",
        )
        .await?;
        Ok(())
    })
}

#[test]
fn admin_identity_claim_is_replaced_only_by_the_same_pair() -> TestResult {
    run_case("identity_reclaim", None, async |connection, _url| {
        for [operation, delivery] in [
            [
                "00000000-0000-7000-8000-000000000011",
                "00000000-0000-7000-8000-000000000012",
            ],
            [
                "00000000-0000-7000-8000-000000000013",
                "00000000-0000-7000-8000-000000000013",
            ],
        ] {
            sqlx::query("INSERT INTO admin_command_claims VALUES ($1::uuid,$2::uuid,'live')")
                .bind(operation)
                .bind(delivery)
                .execute(&mut *connection)
                .await?;
            reclaim(connection, [operation, delivery], "live").await?;
        }
        Ok(())
    })
}

async fn reclaim(
    connection: &mut PgConnection,
    [operation, delivery]: [&str; 2],
    binding: &str,
) -> TestResult {
    let mut tx = connection.begin().await?;
    let removed = sqlx::query(
        "DELETE FROM admin_command_claims WHERE operation_id=$1::uuid AND request_id=$2::uuid",
    )
    .bind(operation)
    .bind(delivery)
    .execute(&mut *tx)
    .await?;
    assert_eq!(removed.rows_affected(), 1);
    let other = "00000000-0000-7000-8000-0000000000ff";
    for (operation, delivery, binding) in [
        (operation, delivery, "changed"),
        (operation, other, binding),
        (other, delivery, binding),
    ] {
        let mut attempt = tx.begin().await?;
        let refused =
            sqlx::query("INSERT INTO admin_command_claims VALUES ($1::uuid,$2::uuid,$3)")
                .bind(operation)
                .bind(delivery)
                .bind(binding)
                .execute(&mut *attempt)
                .await;
        assert_eq!(
            refused
                .as_ref()
                .err()
                .and_then(sqlx::Error::as_database_error)
                .and_then(|error| error.code())
                .as_deref(),
            Some("23505"),
            "{refused:?}"
        );
        attempt.rollback().await?;
    }
    sqlx::query("INSERT INTO admin_command_claims VALUES ($1::uuid,$2::uuid,$3)")
        .bind(operation)
        .bind(delivery)
        .bind(binding)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

#[test]
fn admin_identity_journal_evidence_survives_queue_retirement() -> TestResult {
    run_case("identity_journal_evidence", Some(4419), async |connection, _| {
        for backfill in [true, false] {
            let [logical, delivery] = [Uuid::now_v7(), Uuid::now_v7()];
            let envelope = request(Lane::Adm4, [logical, delivery])?;
            let mut body = json!({
                "request_id": delivery,
                "admin_operation_id": logical,
                "agent_id": "agent",
                "agent_build": env!("CARGO_PKG_VERSION"),
                "status": "rejected",
                "error": {"code": "ADM_FORBIDDEN", "message": "This actor cannot read policy", "retryable": false},
                "result": null,
                "dry_run_preview": null,
                "game_ledger_id": null,
                "audit_event_ids": [],
                "effective_revision": null,
                "progress": null,
                "completed_at": "2026-12-07T00:00:01Z"
            });
            sign(&mut body)?;
            let mut agent = connection.begin().await?;
            set_principal(&mut agent, "oteryn_game_admin_agent").await?;
            assert_eq!(admin_journal(&mut agent, &envelope).await?, 1);
            for result in [json!({"status": "succeeded"}), body.clone()] {
                let updated = sqlx::query(
                    "UPDATE admin_result_delivery SET body=$2 WHERE agent_id='agent' AND request_id=$1",
                )
                .bind(delivery)
                .bind(result)
                .execute(&mut *agent)
                .await?;
                assert_eq!(updated.rows_affected(), 1);
            }
            agent.commit().await?;
            if backfill {
                migrate(connection).await?;
            }

            let mut agent = connection.begin().await?;
            set_principal(&mut agent, "oteryn_game_admin_agent").await?;
            let deleted = sqlx::query(
                "DELETE FROM admin_result_delivery WHERE agent_id='agent' AND request_id=$1",
            )
            .bind(delivery)
            .execute(&mut *agent)
            .await?;
            assert_eq!(deleted.rows_affected(), 1);
            agent.commit().await?;

            let mut control = connection.begin().await?;
            set_principal(&mut control, "oteryn_game_control").await?;
            let retained: Value = sqlx::query_scalar(
                "SELECT body FROM admin_identity_journal_evidence WHERE id=$1",
            )
            .bind(delivery)
            .fetch_one(&mut *control)
            .await?;
            assert_eq!(retained, body);
            control.rollback().await?;
        }
        Ok(())
    })
}

#[test]
fn admin_revision_zero_requires_control_activation() -> TestResult {
    run_case("identity_revision_zero", None, async |connection, _| {
        let untouched: bool = sqlx::query_scalar(
            "SELECT revision = 0 AND environment IS NULL AND grants = '[]' FROM admin_effect_authority",
        )
        .fetch_one(&mut *connection)
        .await?;
        assert!(untouched);

        let mut agent = connection.begin().await?;
        set_principal(&mut agent, "oteryn_game_admin_agent").await?;
        let refused = sqlx::query("SELECT game_admin_replace_effect_authority('test',1,'[]'::jsonb)")
            .execute(&mut *agent)
            .await;
        assert!(matches!(refused, Err(ref error) if error.as_database_error()
            .and_then(sqlx::error::DatabaseError::code).as_deref() == Some("42501")));
        agent.rollback().await?;

        let mut control = connection.begin().await?;
        set_principal(&mut control, "oteryn_game_control").await?;
        for (revision, accepted) in [(0_i64, false), (1, true), (1, false)] {
            let installed: bool = sqlx::query_scalar(
                "SELECT game_admin_replace_effect_authority('test',$1,'[]'::jsonb)",
            )
            .bind(revision)
            .fetch_one(&mut *control)
            .await?;
            assert_eq!(installed, accepted);
        }
        control.rollback().await?;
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
