//! GPO-11: the list of the event definitions of a World.
use super::gpo11_reserved_raid_cancel::{DEFINITION, run};
use crate::bestiary_postgres_harness as fixture;
use oteryn_admin_contracts::EventDefinitionPage;
use sqlx::{PgConnection, types::Json};

#[test]
fn gpo11_event_definitions_show_the_active_schedules_and_whether_one_can_start()
-> fixture::TestResult {
    run(listed)
}

async fn page(
    conn: &mut PgConnection,
    after: Option<&str>,
    limit: i32,
) -> fixture::TestResult<EventDefinitionPage> {
    sqlx::query("SET LOCAL ROLE oteryn_game_admin_read")
        .execute(&mut *conn)
        .await?;
    let Json(page) =
        sqlx::query_scalar("SELECT admin_read.event_definitions(encode($1,'hex')::uuid,$2,$3)")
            .bind(fixture::id(fixture::WORLD).as_slice())
            .bind(after)
            .bind(limit)
            .fetch_one(&mut *conn)
            .await?;
    sqlx::query("RESET ROLE").execute(conn).await?;
    Ok(page)
}

async fn listed(h: &fixture::Harness, now: i64) -> fixture::TestResult {
    let mut tx = h.pool.begin().await?;
    // The fixture reserved one raid. A reservation is an active instance, so nothing can start.
    let first = page(&mut tx, None, 50).await?;
    let [definition] = first.definitions.as_slice() else {
        return Err(format!("expected one definition: {first:?}").into());
    };
    assert_eq!(definition.event_definition_id, DEFINITION);
    assert_eq!(definition.definition_revision, "07".repeat(32));
    assert_eq!(definition.state_revision, "1");
    assert_eq!(definition.reset_epoch, "1");
    assert!(definition.active_instance_id.is_some());
    assert!(!definition.startable);

    // Without it the raid can start, and only the source kind the scheduler takes counts.
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_world_raid_firings SET state=2")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_world_raid_scheduler_clocks VALUES (encode($1,'hex')::uuid,1,$2)
         ON CONFLICT (world_id) DO UPDATE SET reset_epoch=1,last_end_at_ms=$2",
    )
    .bind(fixture::id(fixture::WORLD).as_slice())
    .bind(now)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_world_raid_schedules(world_id,raid_key,revision,reset_epoch,check_ordinal,next_firing_ordinal,next_check_at_ms,retired)
         SELECT world_id,key,1,1,1,1,next_check_at_ms,retired FROM (SELECT world_id,next_check_at_ms FROM game_world_raid_schedules) one,
                (VALUES ('raid:zz.kind',false),('raid:zz.retired',true)) added(key,retired)",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_world_raid_schedule_sources
         SELECT world_id,raid_key,2 FROM game_world_raid_schedules WHERE raid_key='raid:zz.kind'",
    )
    .execute(&mut *tx)
    .await?;
    let first = page(&mut tx, None, 1).await?;
    assert_eq!(first.definitions.len(), 1);
    assert!(first.definitions[0].startable);
    assert!(first.definitions[0].active_instance_id.is_none());
    let cursor = first.next_cursor.ok_or("second page missing")?;
    assert_eq!(cursor, DEFINITION);
    let second = page(&mut tx, Some(&cursor), 1).await?;
    assert_eq!(second.definitions[0].event_definition_id, "raid:zz.kind");
    assert!(!second.definitions[0].startable);
    // A retired schedule is no definition of the World any more.
    assert!(second.next_cursor.is_none());

    sqlx::query("DELETE FROM game_world_reset_active")
        .execute(&mut *tx)
        .await?;
    assert!(page(&mut tx, None, 50).await?.definitions.is_empty());
    tx.rollback().await?;
    Ok(())
}
