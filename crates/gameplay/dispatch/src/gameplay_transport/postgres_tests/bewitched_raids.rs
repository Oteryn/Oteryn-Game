//! Calendar scheduling, durable wave claim and pending-effect replay.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::raid_schedule::{
    CalendarRaidCadence, CalendarRaidScheduleCandidate, RaidScheduleCandidate, RaidSchedulerCheck,
};
use crate::foundation::ScopeOwnershipGeneration;
use oteryn_gameplay_encounter_rules::raid::{CatalogueSchedule, RaidCatalogue};

#[test]
fn bewitched_raid_slots_and_boss_replay() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, "bewitched_raids", true, false)
                    .await?;
                eprintln!("POSTGRES_DATABASE_READY: bewitched_raid_slots_and_boss_replay db ready");
                let result = exercise(&h).await;
                let cleanup = h.cleanup().await;
                result?;
                cleanup
            })
            .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "Bewitched thread panicked")??;
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let world = deps.admitted.world_id;
    let channel = deps.admitted.channel_id;
    let bundle = [7; 32];
    use crate::durability::raid_runner::CommittedRaidAction;
    use oteryn_gameplay_encounter_rules::raid::CHECK_INTERVAL_MS;
    let key = crate::content::ProductionKey::new("oteryn:raid.bewitched").map_err(debug)?;
    let catalogue = RaidCatalogue::embedded().map_err(debug)?;
    let raid = catalogue.get(&key).ok_or("raid")?;
    let CatalogueSchedule::Calendar {
        window: Some(window),
        interval_ms: Some(interval_ms),
        repeat,
    } = raid.schedule
    else {
        return Err("calendar".into());
    };
    let firing_id = id(81);
    let definition = raid.select(bundle, firing_id).map_err(debug)?.definition;
    let generation = ScopeOwnershipGeneration::new(1).map_err(debug)?;
    let rule = oteryn_gameplay_world_change::rounds::bewitched()?;
    let start:i64=sqlx::query_scalar("SELECT extract(epoch FROM (make_date(2026,$1,$2)+time '10:00') AT TIME ZONE 'Europe/Berlin')::bigint").bind(rule.start_month).bind(rule.start_day).fetch_one(&h.pool).await?;
    // Pick a boot offset whose first independent tick draws the optional boss.
    let boot = (start..start + rule.wave_seconds)
        .find(|boot| {
            rule.raid
                .draw(world.as_bytes(), boot + rule.raid.interval_seconds)
                == Some(true)
        })
        .ok_or("boss slot")?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,'round-map',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp($3::bigint),'2026-06')")
        .bind(world.as_bytes().as_slice()).bind(bundle.as_slice()).bind(boot).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    let mut request = RaidSchedulerCheck {
        world,
        channel,
        generation,
        reset_epoch: 1,
        now_ms: boot * 1000,
        bundle_digest: bundle,
        candidates: vec![RaidScheduleCandidate {
            key,
            definition: definition.clone(),
            eligible: true,
            calendar: None,
            firing_id,
            global_margin_ms: 0,
            lua: None,
            defeat_gate: None,
            calendar_window: Some(CalendarRaidScheduleCandidate {
                window: window.window(),
                cadence: CalendarRaidCadence::Interval {
                    interval_ms,
                    repeat,
                },
            }),
        }],
    };
    assert_eq!(i64::from(interval_ms), rule.raid.interval_seconds * 1000);
    let tick = boot * 1000 + i64::from(interval_ms);
    for at in [
        boot * 1000,
        boot * 1000 + CHECK_INTERVAL_MS,
        tick - CHECK_INTERVAL_MS,
    ] {
        request.now_ms = at;
        assert!(
            h.root
                .check_raid_schedules(&authority, &h.node, request.clone())
                .await?
                .firings
                .is_empty(),
            "unexpected early raid at {at}"
        );
    }
    request.now_ms = tick;
    assert_eq!(
        h.root
            .check_raid_schedules(&authority, &h.node, request.clone())
            .await?
            .firings
            .len(),
        1
    );
    assert!(
        h.root
            .check_raid_schedules(&authority, &h.node, request)
            .await?
            .firings
            .is_empty()
    );
    let advance = || {
        h.root.advance_raid_run(
            &h.node,
            firing_id,
            channel,
            generation,
            definition.clone(),
            tick,
        )
    };
    let warning = advance().await?.ok_or("warning")?;
    assert!(matches!(
        warning.action,
        CommittedRaidAction::Announcement { .. }
    ));
    h.root
        .acknowledge_raid_effect(&h.node, warning.identity, vec![], tick)
        .await?;
    let wave = advance().await?.ok_or("wave")?;
    let CommittedRaidAction::Wave { creatures, .. } = &wave.action else {
        return Err("expected wave".into());
    };
    assert_eq!(
        creatures
            .iter()
            .filter(|c| c.creature.as_str() == "oteryn:creature.bane_lord")
            .count(),
        1
    );
    assert!((20..=35).contains(&(creatures.len() - 1)));
    let replay = advance().await?.ok_or("replay")?;
    assert!(replay.replayed);
    assert_eq!(wave.action, replay.action);
    Ok(())
}
