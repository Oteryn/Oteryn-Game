use crate::bestiary_postgres_harness as fixture;
use oteryn_gameplay_durability::admin_effects::{
    Attempt, AttemptError, AuthorityError, authorize_effect, lock_effect_attempt,
    record_effect_attempt, register_effect_attempt,
};
use serde_json::{Value, json};
use sqlx::types::Json;

#[test]
fn admin_effect_current_requester_and_approver_grants_are_fenced_until_commit()
-> fixture::TestResult {
    run_case("admin_effect_authority", exercise)
}

#[test]
fn admin_effect_attempt_is_immutable_and_fenced_by_the_route_epoch() -> fixture::TestResult {
    run_case("admin_effect_attempt", exercise_attempts)
}

fn run_case(
    tag: &'static str,
    case: impl AsyncFnOnce(&sqlx::PgPool) -> fixture::TestResult + Send + 'static,
) -> fixture::TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let harness = fixture::Harness::create(admin, tag, true).await?;
                    let result = case(&harness.pool).await;
                    harness.cleanup().await?;
                    result
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "admin authority test thread panicked")?
        .map_err(Into::into)
}

async fn install(pool: &sqlx::PgPool, revision: i64, grants: Value) -> fixture::TestResult {
    let changed: bool =
        sqlx::query_scalar("SELECT game_admin_replace_effect_authority('test',$1,$2)")
            .bind(revision)
            .bind(Json(grants))
            .fetch_one(pool)
            .await?;
    assert!(changed);
    Ok(())
}

async fn exercise(pool: &sqlx::PgPool) -> fixture::TestResult {
    let target = json!({
        "world_id":"00000000-0000-0000-0000-000000000111",
        "node_id":null, "account_ref":null, "character_id":null
    });
    let request_id = "0197b300-8000-7000-8000-000000000011";
    let request = json!({
        "kind":"command","operation":"world.state.set","operation_version":1,
        "request_id":request_id,"admin_operation_id":"0197b300-8000-7000-8000-000000000012",
        "actor":{"admin_id":"requester","permission":"game.world.config"},
        "approvals":[{"admin_id":"approver"}],"risk_class":"R4","dry_run":false,
        "issued_at":"2000-01-01T00:00:00Z","expires_at":"2099-01-01T00:00:00Z",
        "target":target
    });
    let grant = |actor| {
        json!({
            "admin_id":actor,"operation":"world.state.set","version":1,
            "permission":"game.world.config","target":target
        })
    };
    let targets = [target.clone()];
    let mut tx = pool.begin().await?;
    assert!(matches!(
        authorize_effect(&mut tx, &request, &targets).await,
        Err(AuthorityError::Forbidden)
    ));
    tx.rollback().await?;

    install(pool, 1, json!([grant("requester")])).await?;
    let mut tx = pool.begin().await?;
    assert!(matches!(
        authorize_effect(&mut tx, &request, &targets).await,
        Err(AuthorityError::Forbidden)
    ));
    tx.rollback().await?;

    install(pool, 2, json!([grant("requester"), grant("approver")])).await?;
    let mut tx = pool.begin().await?;
    let mut foreign = target.clone();
    foreign["world_id"] = json!("00000000-0000-0000-0000-000000000112");
    assert!(matches!(
        authorize_effect(&mut tx, &request, &[foreign]).await,
        Err(AuthorityError::Forbidden)
    ));
    authorize_effect(&mut tx, &request, &targets)
        .await
        .map_err(fixture::debug)?;

    let mut control = pool.begin().await?;
    let blocked = sqlx::query("SELECT singleton FROM admin_effect_authority FOR UPDATE NOWAIT")
        .fetch_one(&mut *control)
        .await;
    assert!(
        matches!(blocked, Err(sqlx::Error::Database(db)) if db.code().as_deref() == Some("55P03"))
    );
    control.rollback().await?;
    tx.commit().await?;
    let checked: i64 = sqlx::query_scalar(
        "SELECT authority_revision FROM admin_effect_authorization_audit WHERE request_id=$1::uuid",
    )
    .bind(request_id)
    .fetch_one(pool)
    .await?;
    assert_eq!(checked, 2);

    install(pool, 3, json!([grant("approver")])).await?;
    let mut tx = pool.begin().await?;
    assert!(matches!(
        authorize_effect(&mut tx, &request, &targets).await,
        Err(AuthorityError::Forbidden)
    ));
    tx.rollback().await?;
    Ok(())
}

async fn exercise_attempts(pool: &sqlx::PgPool) -> fixture::TestResult {
    let mut request = json!({
        "kind":"command","operation":"world.state.set","operation_version":1,
        "request_id":"0197b300-8000-7000-8000-000000000021",
        "admin_operation_id":"0197b300-8000-7000-8000-000000000022","target":{}
    });
    install(pool, 1, json!([])).await?;
    let owner = |agent, epoch| {
        sqlx::query_scalar::<_, bool>("SELECT game_admin_set_effect_owner('global',$1,$2)")
            .bind(agent)
            .bind(epoch)
            .fetch_one(pool)
    };
    assert!(owner("agent-1", 1_i64).await?);
    let mut tx = pool.begin().await?;
    let digest = "A".repeat(43);
    let register = register_effect_attempt;
    assert!(matches!(
        register(&mut tx, &request, &digest, "agent-1", 1).await,
        Ok(Attempt::Registered)
    ));
    assert!(matches!(
        register(&mut tx, &request, &digest, "agent-1", 1).await,
        Ok(Attempt::Registered)
    ));
    assert!(matches!(
        register(&mut tx, &request, &"B".repeat(43), "agent-1", 1).await,
        Err(AttemptError::Conflict)
    ));
    record_effect_attempt(&mut tx, &request, "agent-1", &json!({"request_id":request["request_id"],"admin_operation_id":request["admin_operation_id"]})).await.map_err(fixture::debug)?;
    tx.commit().await?;

    let mut tx = pool.begin().await?;
    assert!(matches!(
        lock_effect_attempt(&mut tx, &request, "agent-1").await,
        Ok(Attempt::Recorded)
    ));
    tx.rollback().await?;
    assert!(owner("agent-2", 2_i64).await?);

    let mut tx = pool.begin().await?;
    assert!(matches!(
        lock_effect_attempt(&mut tx, &request, "agent-1").await,
        Err(AttemptError::Superseded)
    ));
    request["request_id"] = json!("0197b300-8000-7000-8000-000000000023");
    assert!(matches!(
        register(&mut tx, &request, &digest, "agent-2", 2).await,
        Err(AttemptError::Conflict)
    ));
    tx.rollback().await?;
    Ok(())
}
