use super::read_executors::{
    ACCOUNT, CHARACTER, OTHER_WORLD, SESSION, WORLD, assert_error, read_request, regression,
    result, start_session, validate_schema,
};
use super::*;
use serde_json::Value;

const OP: Operation = Operation::AccountSessionRevocationStatusGet;
const RECEIPT: &str = "019a5620-0000-7000-8000-000000000091";
const FOREIGN: &str = "019a5620-0000-7000-8000-000000000092";
const STRANGER: &str = "019a5620-0000-7000-8000-000000000042";

fn poll(revocation: &str, account: &str) -> Result<Request, WireError> {
    read_request(
        OP,
        json!({"world_id": WORLD}),
        json!({"revocation_id": revocation, "account_id": account}),
    )
}

/// The page acknowledgement of the stream reader: receipt, floor, marker and cursor.
async fn apply(pool: &sqlx::PgPool) -> Result<(), WireError> {
    pool.execute(sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "BEGIN;
         SET LOCAL session_replication_role=replica;
         INSERT INTO game_security_revocations VALUES
             ('{RECEIPT}','{ACCOUNT}',12,4,1794000000000),('{FOREIGN}','{STRANGER}',3,4,1794000000000);
         INSERT INTO game_security_revocation_floors VALUES ('{ACCOUNT}',12);
         UPDATE game_durability_reconnect_sessions SET security_revoked=true WHERE account_id='{ACCOUNT}';
         COMMIT;"
    ))))
    .await?;
    Ok(())
}

async fn session(pool: &sqlx::PgPool, change: &str) -> Result<(), WireError> {
    pool.execute(sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "BEGIN;
         SET LOCAL session_replication_role=replica;
         UPDATE game_durability_reconnect_sessions SET {change} WHERE game_session_id='{SESSION}';
         COMMIT;"
    ))))
    .await?;
    Ok(())
}

async fn stream_read(pool: &sqlx::PgPool, age_seconds: i32) -> Result<(), WireError> {
    sqlx::query(
        "INSERT INTO game_platform_stream_cursors(stream,stream_cursor,advanced_at)
         VALUES(3,'v1:1',statement_timestamp()-make_interval(secs=>$1))
         ON CONFLICT(stream) DO UPDATE SET advanced_at=excluded.advanced_at",
    )
    .bind(f64::from(age_seconds))
    .execute(pool)
    .await?;
    Ok(())
}

#[test]
fn postgres_revocation_status_follows_the_receipt_and_the_open_session() -> Result<(), WireError> {
    regression(async |pool, mut agent| {
        let schemas = schemas()?;
        let schema: Value =
            serde_json::from_str(&schemas[&format!("{}.result.schema.json", OP.name())])?;
        let mut status = async || {
            let value = result(&mut agent, &poll(RECEIPT, ACCOUNT)?).await?;
            validate_schema(&schema, &schema, &value);
            Ok::<Value, WireError>(value)
        };
        start_session(pool).await?;
        session(
            pool,
            "session_state=2,current_transport_ref=decode(repeat('09',16),'hex')",
        )
        .await?;

        // The stream was never read, or was read too long ago.
        sqlx::query("DELETE FROM game_platform_stream_cursors WHERE stream=3")
            .execute(pool)
            .await?;
        let value = status().await?;
        assert_eq!(value["state"], "not_received");
        for member in [
            "cause",
            "native_security_generation",
            "effective_at_ms",
            "account_floor_generation",
            "open_session",
            "stream_last_read_at_ms",
        ] {
            assert!(value[member].is_null(), "{member}");
        }
        assert_eq!(value["stream_fresh"], false);
        stream_read(pool, 40).await?;
        let value = status().await?;
        assert!(value["stream_last_read_at_ms"].is_string());
        assert_eq!(value["stream_fresh"], false);
        stream_read(pool, 1).await?;
        assert_eq!(status().await?["stream_fresh"], true);

        apply(pool).await?;
        let value = status().await?;
        assert_eq!(value["state"], "applied_release_pending");
        assert_eq!(value["cause"], 4);
        assert_eq!(value["native_security_generation"], "12");
        assert_eq!(value["effective_at_ms"], "1794000000000");
        assert_eq!(value["account_floor_generation"], "12");
        assert_eq!(
            value["open_session"],
            json!({"world_id": WORLD, "character_id": CHARACTER,
                   "session_generation": "1", "control": "connected"})
        );
        session(pool, "session_state=1,current_transport_ref=NULL").await?;
        assert_eq!(status().await?["open_session"]["control"], "lost");

        // A session in another World is reported without its Character.
        session(pool, &format!("world_id='{OTHER_WORLD}'")).await?;
        let value = status().await?;
        assert_eq!(value["state"], "applied_release_pending");
        assert!(value["open_session"].is_null());
        assert_eq!(value["open_session_outside_scope"], true);

        // A later login at the raised generation is not a revoked session.
        session(pool, &format!("world_id='{WORLD}',security_revoked=false")).await?;
        assert_eq!(status().await?["state"], "applied_no_revoked_session");
        session(pool, "session_state=3,security_revoked=true").await?;
        let value = status().await?;
        assert_eq!(value["state"], "applied_no_revoked_session");
        assert_eq!(value["open_session_outside_scope"], false);
        Ok(())
    })
}

#[test]
fn postgres_revocation_status_hides_other_accounts() -> Result<(), WireError> {
    regression(async |pool, mut agent| {
        apply(pool).await?;
        for (revocation, account) in [
            (FOREIGN, ACCOUNT),
            (RECEIPT, STRANGER),
            (FOREIGN, STRANGER),
            (SESSION, STRANGER),
        ] {
            assert_error(
                &mut agent,
                &poll(revocation, account)?,
                ErrorCode::AdmTargetNotFound,
            )
            .await?;
        }

        // The reader role reaches the function and none of its tables.
        let mut transaction = pool.begin().await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_admin_read")
            .execute(&mut *transaction)
            .await?;
        let state: Option<String> = sqlx::query_scalar(
            "SELECT admin_read.account_session_revocation_status($1::uuid,$2::uuid,$3::uuid)->>'state'",
        )
        .bind(WORLD)
        .bind(ACCOUNT)
        .bind(RECEIPT)
        .fetch_one(&mut *transaction)
        .await?;
        assert_eq!(state.as_deref(), Some("applied_no_revoked_session"));
        assert!(
            sqlx::query("SELECT 1 FROM public.game_security_revocations")
                .execute(&mut *transaction)
                .await
                .is_err()
        );
        Ok(())
    })
}

#[test]
fn revocation_status_is_offered_only_by_policy() -> Result<(), WireError> {
    let mut agent = crate::tests::channel::agent()?;
    agent.config.worlds = vec![WORLD.into()];
    assert!(!agent.operations().contains(OP.name()));
    agent.policy.operations.insert(
        OP.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: OP.minimum(),
            allowed_permissions: [OP.permission().into()].into(),
            worlds: [WORLD.into()].into(),
        },
    );
    assert!(agent.operations().contains(OP.name()));
    Ok(())
}
