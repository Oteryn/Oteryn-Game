use crate::{Database, TestResult};
use sqlx::{Connection, PgConnection};

use serde_json::{Value, json};
use sqlx::types::Uuid;

#[derive(Clone, Copy)]
enum Lane {
    Attempt,
    Adm4,
}
#[test]
fn admin_identity_reservation_is_atomic_across_writers() -> TestResult {
    run_case("identity_matrix", None, async |connection, _| {
        let activated: bool =
            sqlx::query_scalar("SELECT game_admin_replace_effect_authority('test',1,'[]'::jsonb)")
                .fetch_one(&mut *connection)
                .await?;
        assert!(activated);
        sqlx::query("INSERT INTO admin_effect_owners VALUES ('global','agent',1)")
            .execute(&mut *connection)
            .await?;
        for reverse in [false, true] {
            for (left, right) in [(0, 0), (1, 1), (0, 1), (1, 0)] {
                let attempt = [Uuid::now_v7(), Uuid::now_v7()];
                let mut journal = [Uuid::now_v7(), Uuid::now_v7()];
                journal[right] = attempt[left];
                let mut tx = connection.begin().await?;
                set_principal(&mut tx, "oteryn_game_admin_agent").await?;
                let envelope = request(Lane::Adm4, journal)?;
                if reverse {
                    assert_eq!(admin_journal(&mut tx, &envelope).await?, 1);
                }
                let command = request(Lane::Attempt, attempt)?;
                let typed = serde_json::from_value(command.clone())?;
                let digest = oteryn_admin_contracts::effect_command_digest(&typed)
                    .map_err(|e| e.to_string())?;
                let decision: String = sqlx::query_scalar(
                    "SELECT game_admin_register_effect_attempt($1,$2,'agent',1)",
                )
                .bind(&command)
                .bind(digest)
                .fetch_one(&mut *tx)
                .await?;
                if reverse {
                    assert_eq!(decision, "conflict");
                } else {
                    assert_eq!(decision, "registered");
                    let err = admin_journal(&mut tx, &envelope)
                        .await
                        .expect_err("cross-writer collision");
                    assert_eq!(
                        err.as_database_error().and_then(|e| e.code()).as_deref(),
                        Some("23505")
                    );
                }
                tx.rollback().await?;
                let occupied: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM admin_identity_registry WHERE id=ANY($1)",
                )
                .bind([attempt[0], attempt[1], journal[0], journal[1]].as_slice())
                .fetch_one(&mut *connection)
                .await?;
                assert_eq!(occupied, 0);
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
    })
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
