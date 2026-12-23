//! Apply the real migration ledger and read the binding through the Channel boot owner.
use super::DurabilityRoot;
use crate::bestiary_postgres_harness::{TestResult, configured_admin, debug, id, runtime};
use crate::foundation::WorldId;
use oteryn_gameplay_world_change::counter::{CounterKind, CounterState};
use sqlx::{Connection, Executor, PgConnection};

#[derive(Clone, Copy)]
enum Scenario {
    Upgrade,
    LegacyBinding,
    FirstReset,
}

#[test]
fn q115_counter_migrations_upgrade_a_world_with_an_active_epoch_postgres() -> TestResult {
    run(Scenario::Upgrade)
}

#[test]
fn q115_channel_boot_reads_sealed_pre_roshamuul_bindings_postgres() -> TestResult {
    run(Scenario::LegacyBinding)
}

#[test]
fn q115_fresh_world_first_reset_admits_all_counters_postgres() -> TestResult {
    run(Scenario::FirstReset)
}

fn run(scenario: Scenario) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            runtime()
                .and_then(|rt| rt.block_on(exercise(admin, scenario)))
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "World counter PostgreSQL thread")??;
    Ok(())
}

async fn exercise(admin_url: String, scenario: Scenario) -> TestResult {
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let name = format!("q115_counter_{suffix}");
    let url = format!(
        "{}/{}",
        admin_url.strip_suffix("/postgres").ok_or("admin URL")?,
        name
    );
    let mut admin = PgConnection::connect(&admin_url).await?;
    admin
        .execute(sqlx::query(sqlx::AssertSqlSafe(format!(
            "CREATE DATABASE {name}"
        ))))
        .await?;
    let result = async {
        let mut connection = PgConnection::connect(&url).await?;
        let ledger = &crate::GAME_MIGRATOR;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        if matches!(scenario, Scenario::Upgrade) {
            let predecessor = sqlx::migrate::Migrator::with_migrations(
                ledger.iter().filter(|migration| migration.version < 3822).cloned().collect(),
            );
            predecessor.run(&mut connection).await?;
            seed_active(&mut connection, world).await?;
            for &kind in &CounterKind::ALL[..CounterKind::PoacherCaves.index()] {
                sqlx::query("INSERT INTO game_world_change_counters(world_id,change_key,reset_epoch,state) VALUES(encode($1,'hex')::uuid,$2,1,$3)")
                    .bind(world.as_bytes().as_slice()).bind(kind.key())
                    .bind(serde_json::to_value(CounterState::new(kind, 1, false))?)
                    .execute(&mut connection).await?;
            }
            crate::durability::MigrationExecutor::connect_migration(&url).await?.apply_embedded_ledger().await?;
            let keys: Vec<String> = sqlx::query_scalar("SELECT change_key FROM game_world_change_counters WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=1 ORDER BY change_key COLLATE \"C\"")
                .bind(world.as_bytes().as_slice()).fetch_all(&mut connection).await?;
            let mut expected: Vec<_> = CounterKind::ALL.iter().copied()
                .filter(|kind| *kind != CounterKind::Thornfire)
                .map(CounterKind::key).collect();
            expected.sort_unstable();
            assert_eq!(keys, expected);
        } else {
            crate::durability::MigrationExecutor::connect_migration(&url).await?.apply_embedded_ledger().await?;
            seed_active(&mut connection, world).await?;
            let root = DurabilityRoot::connect_test_runtime(&url)?;
            assert!(root.maintain_ready_once().await?);
            read_active_world(&root, &mut connection, world, matches!(scenario, Scenario::LegacyBinding)).await?;
        }
        connection.close().await?;
        eprintln!("POSTGRES_CASE_COMPLETED q115_counter");
        Ok::<_, Box<dyn std::error::Error>>(())
    }.await;
    admin
        .execute(sqlx::query(sqlx::AssertSqlSafe(format!(
            "DROP DATABASE {name} WITH (FORCE)"
        ))))
        .await?;
    result
}

async fn read_active_world(
    root: &DurabilityRoot,
    connection: &mut PgConnection,
    world: WorldId,
    legacy: bool,
) -> TestResult {
    if legacy {
        // v1 document for a quiet legacy day, with the original ordered binding array.
        let decision = serde_json::json!({
            "reset_epoch": 1, "thawing": false, "their_masters_voice": false,
            "oriental_trader": null, "grimvale_full_moon": false, "flower_month": false,
            "lightbearer_active": false, "lightbearer_reward_until_ms": 0
        });
        let bytes = concat!(
            r#"{"schema":1,"epoch":1,"selection":{"epoch":1,"fury_gates":null,"fury_exit":"fury_gates/abdendriel","nightmare_isles":"nightmare_isle/ankrahmun-north","thawing":false,"their_masters_voice":false,"oriental_trader":null,"grimvale_full_moon":false,"flower_month":false},"fire_from_the_earth":false,"stampede":false,"world_counters":false,"bindings":["#,
            r#"{"kind":"layer","key":"nightmare_isle/ankrahmun-north","exit_only":false},{"kind":"layer","key":"fury_gates/abdendriel","exit_only":true},{"kind":"spawn_policy","key":"grimvale","variant":"ordinary"},"#,
            r#"{"kind":"counter_policy","key":"deeplings"},{"kind":"counter_policy","key":"demon_wars"},{"kind":"counter_policy","key":"fire_from_the_earth"},{"kind":"counter_policy","key":"hive_born"},{"kind":"counter_policy","key":"overhunting"},{"kind":"counter_policy","key":"the_fire_feathered_serpent"},{"kind":"counter_policy","key":"the_mage_s_tower"},{"kind":"counter_policy","key":"their_masters_voice"},"#,
            r#"{"kind":"raid","key":"raid:abdendriel.whitedeers","requirement":"overhunting@1"},{"kind":"raid","key":"raid:edron.feroxa","requirement":"grimvale"},{"kind":"raid","key":"raid:furyfate.furyosa","requirement":"fury_gates"},{"kind":"raid","key":"raid:porthope.stampede","requirement":"stampede"}]}"#,
        ).as_bytes();
        sqlx::query("INSERT INTO game_world_change_days(world_id,reset_epoch,decision,native_binding_required) VALUES(encode($1,'hex')::uuid,1,$2,true)")
            .bind(world.as_bytes().as_slice()).bind(decision).execute(&mut *connection).await?;
        sqlx::query("INSERT INTO game_world_change_native_bindings(world_id,reset_epoch,bindings,bindings_digest) VALUES(encode($1,'hex')::uuid,1,$2,sha256($2))")
            .bind(world.as_bytes().as_slice()).bind(bytes).execute(&mut *connection).await?;
        // This is the durable read called by Channel boot.
        assert!(root.world_changes(world, 1).await?.is_some());
        let stored: Vec<u8> = sqlx::query_scalar("SELECT bindings FROM game_world_change_native_bindings WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=1")
            .bind(world.as_bytes().as_slice()).fetch_one(&mut *connection).await?;
        assert_eq!(stored, bytes);
    } else {
        let day = root.world_changes(world, 1).await?.ok_or("first reset")?;
        assert_eq!(root.world_changes(world, 1).await?, Some(day));
        let keys: Vec<String> = sqlx::query_scalar("SELECT change_key FROM game_world_change_counters WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=1 ORDER BY change_key COLLATE \"C\"")
            .bind(world.as_bytes().as_slice()).fetch_all(&mut *connection).await?;
        let mut expected = CounterKind::ALL.map(CounterKind::key);
        expected.sort_unstable();
        assert_eq!(keys, expected);
    }
    Ok(())
}

async fn seed_active(connection: &mut sqlx::PgConnection, world: WorldId) -> TestResult {
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,'q115-fixture',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,TIMESTAMPTZ '2030-02-20 06:00 Europe/Berlin','2030-02')")
        .bind(world.as_bytes().as_slice()).bind([1_u8; 32].as_slice()).execute(&mut *connection).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice())
        .execute(&mut *connection)
        .await?;
    Ok(())
}
