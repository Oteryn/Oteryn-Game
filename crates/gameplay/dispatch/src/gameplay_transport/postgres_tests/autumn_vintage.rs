//! The public World owner reads one shared shipment and expires its potion modifier.
use super::TestResult;
use super::fixture::{Harness, debug, id};
use crate::durability::world_event::production::{Batch, Phase, Production};
use crate::durability::world_event::vintage::EVENT;
use crate::foundation::WorldId;

#[test]
fn autumn_vintage_ready_load_extends_reset_window_postgres() -> TestResult {
    run(true)
}

#[test]
fn autumn_vintage_potion_bonus_is_world_scoped_and_expires_postgres() -> TestResult {
    run(false)
}

fn run(grace: bool) -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |_| {
        let h = Harness::create_with_admission_seed(admin, "autumn_vintage", false, false).await?;
        let result = exercise(&h, grace).await;
        h.cleanup().await?;
        result
    })
}

async fn exercise(h: &Harness, grace: bool) -> TestResult {
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let other = WorldId::decode(&id(44)).map_err(debug)?;
    let date = if grace {
        "2026-10-08 06:00 Europe/Berlin"
    } else {
        "2026-10-07 06:00 Europe/Berlin"
    };
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
                 VALUES(encode($1,'hex')::uuid,1,$2,'vintage-fixture-map',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,$3::text::timestamptz,'2026-10')")
        .bind(world.as_bytes().as_slice()).bind([7_u8;32].as_slice()).bind(date).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    sqlx::query("INSERT INTO game_world_event_epochs(world_id,reset_epoch,active,announcement,seasonal_calendar_revision,seasonal_event_keys)
                 VALUES(encode($1,'hex')::uuid,1,false,'',1,$2)")
        .bind(world.as_bytes().as_slice()).bind(if grace { Vec::<String>::new() } else { vec![EVENT.into()] })
        .execute(&h.pool).await?;
    eprintln!("autumn-vintage-postgres-marker: World reset ready");
    let mut state = Production::default();
    if grace {
        assert!(
            h.root
                .active_world_seasonal_events(world, 1)
                .await?
                .is_empty()
        );
        state.batch = Batch {
            phase: Phase::Ready,
            berries: 100,
            treads: 6,
            deadline: 0,
        };
        save(h, world, state).await?;
        assert_eq!(
            h.root.active_world_seasonal_events(world, 1).await?,
            [EVENT]
        );
        assert_eq!(h.root.vintage_status(world, 1).await?, Some(state));
        assert!(!h.root.vintage_potion_bonus(world).await?);
    } else {
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM statement_timestamp()))::bigint")
                .fetch_one(&h.pool)
                .await?;
        state.success_at = Some(now - 7 * 86_400);
        save(h, world, state).await?;
        assert!(!h.root.vintage_potion_bonus(world).await?);
        state.success_at = Some(now);
        save(h, world, state).await?;
        assert!(h.root.vintage_potion_bonus(world).await?);
        assert!(!h.root.vintage_potion_bonus(other).await?);
    }
    Ok(())
}

async fn save(h: &Harness, world: WorldId, state: Production) -> TestResult {
    sqlx::query(
        "INSERT INTO game_world_production VALUES(encode($1,'hex')::uuid,$2,20261,$3)
                 ON CONFLICT(world_id,event_key,cycle) DO UPDATE SET state=excluded.state",
    )
    .bind(world.as_bytes().as_slice())
    .bind(EVENT)
    .bind(sqlx::types::Json(state))
    .execute(&h.pool)
    .await?;
    Ok(())
}
