use crate::bestiary_postgres_harness as fixture;
use crate::foundation::ScopeOwnershipGeneration;
use oteryn_gameplay_encounter_rules::raid::RaidCatalogue;
use serde_json::{Value, json};
use sqlx::{PgConnection, postgres::PgPool};

const WORLD: u8 = fixture::WORLD;
const CHANNEL: u8 = fixture::CHANNEL;
pub(super) const FIRING: u8 = 53;
const OPERATION: u8 = 54;
// The Game content key also used by the GPO-11 observation fixture.
pub(super) const DEFINITION: &str = "raid:abdendriel.bearsandwasps";
const PLAN: &str =
    "SELECT game_event_reserved_raid_cancel_plan(encode($1,'hex')::uuid, encode($2,'hex')::uuid)";
const CANCEL: &str = "SELECT game_event_cancel_reserved_raid($1, encode($2,'hex')::uuid, $3, encode($4,'hex')::uuid, encode($5,'hex')::uuid, $6, $7)";

#[test]
fn gpo11_reserved_raid_cancel_commits_receipt_and_fences_live_callers() -> fixture::TestResult {
    run(committed)
}

#[test]
fn gpo11_reserved_raid_cancel_refuses_stale_issued_expired_and_unprivileged_attempts()
-> fixture::TestResult {
    run(refused)
}

#[test]
fn gpo11_reserved_raid_cancel_is_not_running_on_player_schedule() -> fixture::TestResult {
    run(player_schedule)
}

pub(super) fn run(
    scenario: impl AsyncFnOnce(&fixture::Harness, i64) -> fixture::TestResult + Send + 'static,
) -> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let h = fixture::Harness::create(admin, "gpo11_cancel", false).await?;
                    let outcome = async {
                        let now = seed(&h.pool).await?;
                        eprintln!("gpo11 reserved raid cancellation PostgreSQL ready");
                        scenario(&h, now).await
                    }
                    .await;
                    h.cleanup().await?;
                    outcome
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "GPO-11 cancellation test thread failed")??;
    Ok(())
}

async fn seed(pool: &PgPool) -> fixture::TestResult<i64> {
    let mut tx = pool.begin().await?;
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint")
            .fetch_one(&mut *tx)
            .await?;
    let digest = [7u8; 32];
    let world = fixture::id(WORLD);
    sqlx::query(
        "INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
         VALUES(encode($1,'hex')::uuid,1,$2,'map-1',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,clock_timestamp(),to_char(clock_timestamp() AT TIME ZONE 'Europe/Berlin','YYYY-MM'))",
    )
    .bind(world.as_slice()).bind(digest.as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_slice())
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_world_raid_schedules(world_id,raid_key,revision,reset_epoch,check_ordinal,next_firing_ordinal,next_check_at_ms,retired)
         VALUES(encode($1,'hex')::uuid,$2,1,1,1,2,$3,false)",
    )
    .bind(world.as_slice()).bind(DEFINITION).bind(now + 60_000).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_world_raid_schedule_sources(world_id,raid_key,source_kind)
         VALUES(encode($1,'hex')::uuid,$2,1)",
    )
    .bind(world.as_slice())
    .bind(DEFINITION)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_world_raid_firings(world_id,raid_key,ordinal,firing_id,reset_epoch,fired_at_ms,deadline_ms,bundle_digest,state)
         VALUES(encode($1,'hex')::uuid,$2,1,encode($3,'hex')::uuid,1,$4,$5,$6,1)",
    )
    .bind(world.as_slice()).bind(DEFINITION).bind(fixture::id(FIRING).as_slice())
    .bind(now + 240_000).bind(now + 360_000).bind(digest.as_slice()).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_world_raid_targets(firing_id,channel_id,owner_generation)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1)",
    )
    .bind(fixture::id(FIRING).as_slice())
    .bind(fixture::id(CHANNEL).as_slice())
    .execute(&mut *tx)
    .await?;
    // A polling runner can reserve a zero-progress cursor before a first effect.
    sqlx::query(
        "INSERT INTO game_world_raid_channel_runs(firing_id,channel_id,owner_generation,updated_at_ms)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,$3)",
    )
    .bind(fixture::id(FIRING).as_slice()).bind(fixture::id(CHANNEL).as_slice()).bind(now)
    .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(now)
}

async fn plan(conn: &mut PgConnection) -> Result<Value, sqlx::Error> {
    sqlx::query_scalar(PLAN)
        .bind(fixture::id(WORLD).as_slice())
        .bind(fixture::id(FIRING).as_slice())
        .fetch_one(conn)
        .await
}

async fn cancel(
    conn: &mut PgConnection,
    intent: u8,
    preview: &Value,
    before: i64,
) -> Result<Value, sqlx::Error> {
    sqlx::query_scalar(CANCEL)
        .bind("platform-staging")
        .bind(fixture::id(OPERATION).as_slice())
        .bind([intent; 32].as_slice())
        .bind(fixture::id(WORLD).as_slice())
        .bind(fixture::id(FIRING).as_slice())
        .bind(preview)
        .bind(before)
        .fetch_one(conn)
        .await
}

async fn expect_state(pool: &PgPool, expected: (i16, i64)) -> fixture::TestResult {
    let actual: (i16, i64) = sqlx::query_as(
        "SELECT state,(SELECT count(*) FROM game_event_reserved_raid_cancellations)
         FROM game_world_raid_firings WHERE firing_id=encode($1,'hex')::uuid",
    )
    .bind(fixture::id(FIRING).as_slice())
    .fetch_one(pool)
    .await?;
    assert_eq!(actual, expected);
    Ok(())
}

async fn player_schedule(h: &fixture::Harness, now: i64) -> fixture::TestResult {
    let channel = fixture::scope()?
        .channel_id()
        .ok_or("fixture channel missing")?;
    let before = h.root.query_raid_schedule(channel).await?;
    assert_eq!(before.raid_key, DEFINITION);
    assert!(before.running);
    assert_eq!(before.committed_steps, 0);

    let mut conn = h.pool.acquire().await?;
    let preview = plan(&mut conn).await?;
    let receipt = cancel(&mut conn, 27, &preview, now + 120_000).await?;
    assert_eq!(receipt["new_state"], "CANCELLED");

    let after = h.root.query_raid_schedule(channel).await?;
    assert_eq!(after.raid_key, DEFINITION);
    assert!(!after.running);
    assert_eq!(after.committed_steps, 0);
    Ok(())
}

fn assert_refusal(result: Result<Value, sqlx::Error>, expected: &str) -> fixture::TestResult {
    match result {
        Err(sqlx::Error::Database(error)) => assert_eq!(error.message(), expected),
        other => return Err(format!("expected refusal {expected}, got {other:?}").into()),
    }
    Ok(())
}

async fn committed(h: &fixture::Harness, now: i64) -> fixture::TestResult {
    let mut conn = h.pool.acquire().await?;
    let preview = plan(&mut conn).await?;
    assert_eq!(preview["risk_class"], "R4");
    assert_eq!(preview["old_state"], "SCHEDULED");
    assert_eq!(preview["cleanup_impact"], "NONE");
    let mut tx = h.pool.begin().await?;
    cancel(&mut tx, 27, &preview, now + 120_000).await?;
    assert_refusal(
        cancel(&mut conn, 27, &preview, now + 120_000).await,
        "ADM_BUSY",
    )?;
    expect_state(&h.pool, (1, 0)).await?;
    tx.rollback().await?;
    expect_state(&h.pool, (1, 0)).await?;

    let retained = cancel(&mut conn, 27, &preview, now + 120_000).await?;
    assert_eq!(retained["new_state"], "CANCELLED");
    assert_eq!(retained["state_revision"], "2");
    expect_state(&h.pool, (3, 1)).await?;
    assert_eq!(cancel(&mut conn, 27, &preview, now - 1).await?, retained);
    assert_refusal(
        cancel(&mut conn, 28, &preview, now + 120_000).await,
        "ADM_IDEMPOTENCY_CONFLICT",
    )?;

    let channel = fixture::scope()?
        .channel_id()
        .ok_or("fixture channel missing")?;
    let generation = ScopeOwnershipGeneration::new(1).map_err(fixture::debug)?;
    assert!(h.root.due_raid_firings(channel).await?.is_empty());
    let key = oteryn_gameplay_content::content::ProductionKey::new(DEFINITION)?;
    let catalogue = RaidCatalogue::embedded()?;
    let definition = catalogue
        .get(&key)
        .ok_or("raid definition missing")?
        .select([7; 32], fixture::id(FIRING))?
        .definition;
    assert!(
        h.root
            .advance_raid_run(
                &h.node,
                fixture::id(FIRING),
                channel,
                generation,
                definition,
                now + 245_000
            )
            .await?
            .is_none()
    );
    assert!(
        h.root
            .claim_lost_raid_run(
                &h.node,
                fixture::id(FIRING),
                channel,
                generation,
                now + 245_000
            )
            .await?
            .is_none()
    );
    let stages: i64 = sqlx::query_scalar("SELECT count(*) FROM game_world_raid_step_receipts")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(stages, 0);
    Ok(())
}

async fn refused(h: &fixture::Harness, now: i64) -> fixture::TestResult {
    let mut conn = h.pool.acquire().await?;
    let preview = plan(&mut conn).await?;
    assert_refusal(
        cancel(&mut conn, 27, &json!([]), now + 120_000).await,
        "ADM_INVALID_PARAMS",
    )?;
    let mut tampered = preview.clone();
    tampered["state_revision"] = json!("2");
    assert_refusal(
        cancel(&mut conn, 27, &tampered, now + 120_000).await,
        "ADM_PREVIEW_STALE",
    )?;
    assert_refusal(
        cancel(&mut conn, 27, &preview, now - 1).await,
        "ADM_EXPIRED",
    )?;

    let reachable: bool = sqlx::query_scalar(
        "SELECT bool_or(
            has_function_privilege(role_name, 'game_event_cancel_reserved_raid(text,uuid,bytea,uuid,uuid,jsonb,bigint)', 'EXECUTE')
            OR has_function_privilege(role_name, 'game_event_reserved_raid_cancel_plan(uuid,uuid)', 'EXECUTE')
            OR has_table_privilege(role_name, 'game_event_reserved_raid_cancellations', 'SELECT,INSERT,UPDATE,DELETE,TRUNCATE')
         ) FROM unnest(ARRAY['oteryn_game_runtime', 'oteryn_game_control']) AS roles(role_name)",
    ).fetch_one(&mut *conn).await?;
    assert!(!reachable);
    sqlx::query(
        "INSERT INTO game_world_raid_step_receipts(firing_id,channel_id,step_ordinal,action_kind,committed_at_ms)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,0,1,$3)",
    ).bind(fixture::id(FIRING).as_slice()).bind(fixture::id(CHANNEL).as_slice()).bind(now)
    .execute(&mut *conn).await?;
    assert_refusal(
        cancel(&mut conn, 27, &preview, now + 120_000).await,
        "EVENT_TRANSITION_INVALID",
    )?;
    expect_state(&h.pool, (1, 0)).await
}
