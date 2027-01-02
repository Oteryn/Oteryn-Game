//! Reopen an immutable decision written before the q115 counter policy was qualified.
use super as changes;
use crate::bestiary_postgres_harness::{
    Database, TestResult, configured_admin, debug, id, runtime,
};
use crate::durability::DurabilityRoot;
use oteryn_gameplay_world_change::{bindings::NativeBindings, counter::CounterKind};
use sha2::{Digest, Sha256};
use sqlx::Connection;

#[test]
fn q115_world_day_upgrade_reopens_and_advances_a_preexisting_decision() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async {
        let db = Database::create(admin, "q115_world_day_upgrade", &crate::GAME_MIGRATOR).await?;
        let result = async {
            let root = DurabilityRoot::connect_test_runtime(&db.url)?;
            assert!(root.maintain_ready_once().await?);
            let pool = sqlx::PgPool::connect(&db.url).await?;
            let result = exercise(&root, &pool).await;
            pool.close().await;
            result
        }
        .await;
        db.cleanup().await?;
        result
    })
}

#[test]
fn q115_counter_migrations_upgrade_a_populated_world() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async {
        let predecessor = sqlx::migrate::Migrator::with_migrations(crate::GAME_MIGRATOR.iter().filter(|m| m.version < 3822).cloned().collect());
        let db = Database::create(admin, "q115_counters", &predecessor).await?;
        let result = async {
            let mut connection = sqlx::PgConnection::connect(&db.url).await?;
            let world_id = sqlx::types::Uuid::from_bytes(id(42));
            seed_epoch(&mut connection, world_id, 1).await?;
            sqlx::query("INSERT INTO game_world_reset_active VALUES ($1,1)")
                .bind(world_id)
                .execute(&mut connection)
                .await?;
            crate::GAME_MIGRATOR.run(&mut connection).await?;
            let keys: Vec<String> = sqlx::query_scalar(
                "SELECT change_key FROM game_world_change_counters WHERE world_id=$1 ORDER BY change_key COLLATE \"C\"",
            )
            .bind(world_id)
            .fetch_all(&mut connection)
            .await?;
            assert_eq!(
                keys,
                [
                    CounterKind::Nimmersatt.key(),
                    CounterKind::PoacherCaves.key(),
                    CounterKind::Roshamuul.key(),
                ]
            );
            eprintln!("POSTGRES_CASE_COMPLETED q115_counter_migrations_upgrade_a_populated_world");
            Ok(())
        }.await;
        db.cleanup().await?;
        result
    })
}

async fn seed_epoch<'a>(
    connection: impl sqlx::Executor<'a, Database = sqlx::Postgres>,
    world: sqlx::types::Uuid,
    epoch: i64,
) -> TestResult {
    sqlx::query(
        "INSERT INTO game_world_reset_epochs(world_id, reset_epoch, target_digest, map_revision,
         server_digest, client_digest, frame_digest, calendar, calendar_revision, activated_at, reset_month)
         VALUES ($1,$2,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')",
    )
    .bind(world)
    .bind(epoch)
    .bind([7_u8; 32].as_slice())
    .execute(connection)
    .await?;
    Ok(())
}

async fn exercise(root: &DurabilityRoot, pool: &sqlx::PgPool) -> TestResult {
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let world_id = sqlx::types::Uuid::from_bytes(*world.as_bytes());
    for epoch in [1, 2] {
        seed_epoch(pool, world_id, epoch).await?;
    }
    sqlx::query("INSERT INTO game_world_reset_active VALUES ($1,1)")
        .bind(world_id)
        .execute(pool)
        .await?;

    let mut day = changes::roll(world, 1, 0)?;
    day.world_counters = false;
    let mut decision = serde_json::to_value(day)?;
    let fields = decision.as_object_mut().ok_or("decision fields")?;
    fields.remove("lightbearer_active");
    fields.remove("lightbearer_reward_until_ms");
    let current = NativeBindings::compile(&day)
        .map_err(debug)?
        .encoded()
        .map_err(debug)?;
    let current = String::from_utf8(current)?;
    let legacy = current.replace(",{\"kind\":\"counter_policy\",\"key\":\"roshamuul\"}", "");
    assert_ne!(
        legacy, current,
        "the fixture precedes the Roshamuul binding"
    );
    let legacy = legacy.into_bytes();
    let digest: [u8; 32] = Sha256::digest(&legacy).into();
    sqlx::query("INSERT INTO game_world_change_days VALUES ($1,1,$2,true)")
        .bind(world_id)
        .bind(decision)
        .execute(pool)
        .await?;
    sqlx::query("INSERT INTO game_world_change_native_bindings VALUES ($1,1,$2,$3)")
        .bind(world_id)
        .bind(&legacy)
        .bind(digest.as_slice())
        .execute(pool)
        .await?;

    let loaded = root.world_changes(world, 1).await?.ok_or("reopened day")?;
    assert!(!loaded.lightbearer_active);
    assert_eq!(loaded.lightbearer_reward_until_ms, 0);
    sqlx::query("UPDATE game_world_reset_active SET reset_epoch=2 WHERE world_id=$1")
        .bind(world_id)
        .execute(pool)
        .await?;
    assert!(root.world_changes(world, 2).await?.is_some());
    let keys: Vec<String> = sqlx::query_scalar(
        "SELECT change_key FROM game_world_change_counters WHERE world_id=$1 ORDER BY change_key COLLATE \"C\"",
    )
    .bind(world_id)
    .fetch_all(pool)
    .await?;
    let mut expected: Vec<_> = CounterKind::ALL.into_iter().map(CounterKind::key).collect();
    expected.sort_unstable();
    assert_eq!(keys, expected);
    eprintln!(
        "POSTGRES_CASE_COMPLETED q115_world_day_upgrade_reopens_and_advances_a_preexisting_decision"
    );
    Ok(())
}

/// Every reset draws from the shipped catalogue, so a row this owner cannot place stops the World.
#[test]
fn the_shipped_catalogue_draws_a_reset_day() -> TestResult {
    use oteryn_gameplay_world_change::recipes;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    for epoch in 1..=64 {
        let mut day = changes::roll(world, epoch, 0)?;
        day.recipes = recipes::Selected::roll(world.as_bytes(), epoch)?;
        NativeBindings::compile(&day).map_err(debug)?;
    }
    assert_eq!(recipes::chance_permille("warpath"), Some(373));
    assert_eq!(recipes::chance_permille("oriental_trader"), None);
    Ok(())
}

/// The decision of a day whose Spider Nest was drawn twice: once as an encounter, once as a
/// recipe. Its stored bytes stay, and every read follows the recipe the map shows.
#[test]
fn a_stored_encounter_draw_is_read_as_its_recipe() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async {
        let db = Database::create(admin, "encounter_follows_recipe", &crate::GAME_MIGRATOR).await?;
        let result = async {
            let root = DurabilityRoot::connect_test_runtime(&db.url)?;
            assert!(root.maintain_ready_once().await?);
            let pool = sqlx::PgPool::connect(&db.url).await?;
            let result = read_double_draws(&root, &pool).await;
            pool.close().await;
            result
        }
        .await;
        db.cleanup().await?;
        result
    })
}

async fn read_double_draws(root: &DurabilityRoot, pool: &sqlx::PgPool) -> TestResult {
    use oteryn_gameplay_world_change::{owner::encounters, recipes::Selected};
    let world = crate::foundation::WorldId::decode(&id(43)).map_err(debug)?;
    let world_id = sqlx::types::Uuid::from_bytes(*world.as_bytes());
    let nest = encounters::definitions().first().ok_or("Spider Nest")?;
    // One day whose map opens the nest and one whose map seals it, both drawn the other way.
    let mut wanted = vec![true, false];
    for epoch in 1..=64_u64 {
        let mut day = changes::roll(world, epoch, 0)?;
        day.world_counters = false;
        day.recipes = Selected::roll(world.as_bytes(), epoch)?;
        let drawn = day.encounters;
        let shown = encounters::follow_recipes(drawn, day.recipes);
        if drawn == shown || !wanted.contains(&nest.is_open(shown)) {
            continue;
        }
        wanted.retain(|open| *open != nest.is_open(shown));
        seed_epoch(pool, world_id, i64::try_from(epoch)?).await?;
        sqlx::query("DELETE FROM game_world_reset_active WHERE world_id=$1")
            .bind(world_id)
            .execute(pool)
            .await?;
        sqlx::query("INSERT INTO game_world_reset_active VALUES ($1,$2)")
            .bind(world_id)
            .bind(i64::try_from(epoch)?)
            .execute(pool)
            .await?;
        let decision = serde_json::to_value(day)?;
        let bindings = NativeBindings::compile(&day)
            .map_err(debug)?
            .encoded()
            .map_err(debug)?;
        let digest: [u8; 32] = Sha256::digest(&bindings).into();
        sqlx::query("INSERT INTO game_world_change_days VALUES ($1,$2,$3,true)")
            .bind(world_id)
            .bind(i64::try_from(epoch)?)
            .bind(&decision)
            .execute(pool)
            .await?;
        sqlx::query("INSERT INTO game_world_change_native_bindings VALUES ($1,$2,$3,$4)")
            .bind(world_id)
            .bind(i64::try_from(epoch)?)
            .bind(&bindings)
            .bind(digest.as_slice())
            .execute(pool)
            .await?;
        for _ in 0..2 {
            let read = root
                .world_changes(world, epoch)
                .await?
                .ok_or("stored day")?;
            assert_eq!(read.encounters, shown);
            let layer = nest.layer(shown).ok_or("nest layer")?;
            assert!(read.map_layers().contains(&layer));
        }
        let stored: serde_json::Value = sqlx::query_scalar(
            "SELECT decision FROM game_world_change_days WHERE world_id=$1 AND reset_epoch=$2",
        )
        .bind(world_id)
        .bind(i64::try_from(epoch)?)
        .fetch_one(pool)
        .await?;
        assert_eq!(stored, decision);
    }
    assert!(wanted.is_empty(), "both nest states were read");
    Ok(())
}
