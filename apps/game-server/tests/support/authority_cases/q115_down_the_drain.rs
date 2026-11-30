use crate::bestiary_postgres_harness as fixture;
use crate::durability::world_event::changes;
use oteryn_gameplay_world_change::bindings::NativeBindings;

#[test]
fn down_the_drain_committed_reset_selects_crossing_and_refuses_old_epoch()
-> fixture::TestResult {
    reset_case(false)
}

#[test]
fn down_the_drain_legacy_reset_stays_inactive_without_redraw() -> fixture::TestResult {
    reset_case(true)
}

fn reset_case(legacy: bool) -> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
        fixture::runtime().map_err(fixture::debug)?.block_on(async {
            let h = fixture::Harness::create(admin, "q115_down_the_drain", false).await?;
            let result = exercise(&h, legacy).await;
            h.cleanup().await?;
            result
        }).map_err(fixture::debug)
    })?.join().map_err(|_| "Down the Drain reset thread")?.map_err(Into::into)
}

async fn exercise(h: &fixture::Harness, legacy: bool) -> fixture::TestResult {
    let world = fixture::scope()?.world_id();
    let trials = (1..=128).map(|epoch| changes::roll(world, epoch, 0))
        .collect::<Result<Vec<_>, _>>()?;
    let active = trials.iter().find(|day| day.down_the_drain == Some(true)).ok_or("drained day")?;
    let inactive = trials.iter().find(|day| day.reset_epoch > active.reset_epoch && day.down_the_drain == Some(false)).ok_or("later flooded day")?;

    for day in [active, inactive] {
        sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')")
            .bind(world.as_bytes().as_slice()).bind(day.reset_epoch.to_string()).bind([7_u8; 32].as_slice()).execute(&h.pool).await?;
    }
    if legacy {
        let mut day = *active;
        day.down_the_drain = None;
        day.world_counters = false;
        sqlx::query("INSERT INTO game_world_change_days(world_id,reset_epoch,decision) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3)")
            .bind(world.as_bytes().as_slice()).bind(day.reset_epoch.to_string()).bind(serde_json::to_value(day)?).execute(&h.pool).await?;
    }
    let gate = oteryn_gameplay_world_change::bindings::layer_spawn_gates().map_err(fixture::debug)?
        .iter().find(|gate| gate.layer.starts_with("down_the_drain/")).ok_or("cave spawn policy")?;
    for (index, expected) in [active, inactive].into_iter().enumerate() {
        sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,$2::text::numeric) ON CONFLICT (world_id) DO UPDATE SET reset_epoch=EXCLUDED.reset_epoch")
            .bind(world.as_bytes().as_slice()).bind(expected.reset_epoch.to_string()).execute(&h.pool).await?;
        let day = h.root.world_changes(world, expected.reset_epoch).await?.ok_or("stored day")?;
        assert_eq!(day.down_the_drain, if legacy && index == 0 { None } else { expected.down_the_drain });
        let enters = index == 0 && !legacy;
        assert_eq!(h.root.world_change_active(world, "down_the_drain").await?, enters);
        assert_eq!(NativeBindings::compile(&day).map_err(fixture::debug)?.admits_entry_layer(&gate.layer), enters);
        assert_eq!(h.root.world_changes(world, expected.reset_epoch).await?, Some(day));
    }
    assert!(h.root.world_changes(world, active.reset_epoch).await?.is_none());
    Ok(())
}
