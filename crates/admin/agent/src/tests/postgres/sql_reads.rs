use super::*;
use crate::{
    channel::Agent,
    tests::{channel, sql_read::*},
};
use std::time::Duration;
use uuid::Uuid;

#[test]
fn postgres_guarded_sql_read_scope_receipt_replay_cap_and_timeout() -> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_on_thread(guarded_sql_read)
}

async fn guarded_sql_read(pool: &sqlx::PgPool) -> Result<(), WireError> {
    crate::read::database::MIGRATOR.run(pool).await?;
    pool.execute(include_str!(
        "../../../../../../apps/game-server/migrations/3660_admin_guarded_sql_read.sql"
    ))
    .await?;
    let (view, base, other_view, write): (bool, bool, bool, bool) = sqlx::query_as(
        "SELECT
           has_table_privilege('oteryn_game_admin_sql_read', 'admin_read.sql_characters', 'SELECT'),
           has_table_privilege('oteryn_game_admin_sql_read', 'public.game_character_roots', 'SELECT'),
           has_table_privilege('oteryn_game_admin_sql_read', 'admin_read.character_roots', 'SELECT'),
           has_table_privilege('oteryn_game_admin_sql_read', 'admin_read.sql_characters', 'UPDATE')",
    )
    .fetch_one(pool)
    .await?;
    assert_eq!((view, base, other_view, write), (true, false, false, false));

    let request: Request = serde_json::from_str(include_str!(
        "../../../../../../docs/contracts/admin-control/v1/fixtures/adm-g15/db.query.read.request.json"
    ))?;
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../docs/contracts/admin-control/v1/fixtures/adm-g15/db.query.read.succeeded.json"
    ))?;
    let row = &fixture["result"]["records"][0];
    let character: Uuid = row["character_id"].as_str().ok_or("missing character")?.parse()?;
    let name = row["name"].as_str().ok_or("missing name")?;
    let world: Uuid = WORLD.parse()?;
    let other_world: Uuid = super::read_executors::OTHER_WORLD.parse()?;
    let mut seed = pool.begin().await?;
    seed.execute("SET LOCAL session_replication_role = replica").await?;
    sqlx::query(
        "INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,
            character_revision,profile_revision,ruleset_revision,content_revision,
            starter_template_revision,name)
         VALUES ($1,uuidv7(),$2,1,1,'p','r','c','s',$3),
                (uuidv7(),uuidv7(),$4,1,1,'p','r','c','s','Foreign Reader')",
    )
    .bind(character)
    .bind(world)
    .bind(name)
    .bind(other_world)
    .execute(&mut *seed)
    .await?;
    seed.commit().await?;

    let base = channel::agent()?;
    let read_pool = PgPoolOptions::new()
        .max_connections(1)
        .after_connect(|conn, _| {
            Box::pin(async move {
                conn.execute("SET SESSION AUTHORIZATION oteryn_game_admin_read").await?;
                Ok(())
            })
        })
        .connect_with((*pool.connect_options()).clone())
        .await?;
    let mut agent = Agent {
        config: base.config,
        policy: base.policy,
        transport: base.transport,
        read_pool: Some(read_pool),
        store: PostgresStore { pool: pool.clone() },
        clock: base.clock,
        signing_key: base.signing_key,
    };
    enable_sql_read(&mut agent);

    let result = agent.process(&request).await.map_err(code)?;
    let wire = serde_json::to_value(&result)?;
    assert_eq!(result.status, Status::Succeeded);
    assert_eq!(wire["result"], fixture["result"]);
    verify_signature(&result, &result.signature, &key().verifying_key())?;
    let committed: (serde_json::Value, Vec<u8>) = sqlx::query_as(
        "SELECT i.result, l.canonical_request
         FROM admin_idempotency i JOIN admin_command_ledger l
           ON l.ledger_id = (i.result->>'game_ledger_id')::uuid
         WHERE i.admin_operation_id = $1::uuid",
    )
    .bind(&request.admin_operation_id)
    .fetch_one(pool)
    .await?;
    assert_eq!(committed, (wire.clone(), signed_bytes(&request)?));

    let replay = agent.process(&request).await.map_err(code)?;
    assert_eq!(replay.error.ok_or("missing nonce refusal")?.code, ErrorCode::AdmReplay);
    let mut retained = request.clone();
    retained.nonce = URL_SAFE_NO_PAD.encode([43; 16]);
    resign(&mut retained)?;
    assert_eq!(serde_json::to_value(agent.process(&retained).await.map_err(code)?)?, wire);

    retained.nonce = URL_SAFE_NO_PAD.encode([44; 16]);
    retained.params = json!({"sql":format!("{SQL} LIMIT 1")});
    resign(&mut retained)?;
    let conflict = agent.process(&retained).await.map_err(code)?;
    assert_eq!(conflict.error.ok_or("missing conflict")?.code, ErrorCode::AdmIdempotencyConflict);

    let mut seed = pool.begin().await?;
    seed.execute("SET LOCAL session_replication_role = replica").await?;
    sqlx::query(
        "INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,
            character_revision,profile_revision,ruleset_revision,content_revision,
            starter_template_revision,name)
         SELECT uuidv7(),uuidv7(),$1,1,1,'p','r','c','s','Capped Reader'
         FROM generate_series(1,5000)",
    )
    .bind(world)
    .execute(&mut *seed)
    .await?;
    seed.commit().await?;
    let overflow = agent.process(&sql_request(45, SQL)?).await.map_err(code)?;
    assert_eq!(overflow.error.ok_or("missing cap refusal")?.code, ErrorCode::AdmLimitExceeded);
    let bounded = agent.process(&sql_request(46, &format!("{SQL} LIMIT 1"))?).await.map_err(code)?;
    assert_eq!(serde_json::to_value(bounded)?["result"], fixture["result"]);

    let mut blocker = pool.begin().await?;
    blocker.execute("LOCK TABLE public.game_character_roots IN ACCESS EXCLUSIVE MODE").await?;
    let timeout_request = sql_request(47, SQL)?;
    let timeout = tokio::time::timeout(Duration::from_secs(20), agent.process(&timeout_request))
        .await?
        .map_err(code)?;
    blocker.rollback().await?;
    assert_eq!(timeout.error.ok_or("missing timeout refusal")?.code, ErrorCode::AdmLimitExceeded);

    eprintln!("ADMIN_READ_PG_EXECUTED: guarded roles, world filter, durable receipt, replay, cap and timeout");
    Ok(())
}
