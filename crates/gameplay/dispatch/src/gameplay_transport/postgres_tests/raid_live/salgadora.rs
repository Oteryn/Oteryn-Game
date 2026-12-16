//! Exercise the scheduled Salgadora waves on the published east approach.
use super::{Harness, TestResult, debug, id};
use crate::durability::raid_schedule::{
    CalendarRaidCadence, CalendarRaidScheduleCandidate, RaidScheduleCandidate, RaidSchedulerCheck,
};
use crate::foundation::ScopeOwnershipGeneration;
use crate::gameplay_transport::{ComposedFreshAdmission, raid_live::RaidEffectProgress};
use oteryn_gameplay_encounter_rules::raid::{CatalogueSchedule, RaidCatalogue};
use oteryn_gameplay_entities::carrier::RaidSpawnOutcome;

pub(super) const KEY: &str = "oteryn:raid.salgadora_moonspawn_invasion";
const INTERVAL: i64 = 30 * 60 * 1000;
const JUGGERNAUT: &str = "oteryn:creature.moonspawn_juggernaut";

pub(super) async fn exercise(
    harness: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    catalogue: &RaidCatalogue,
    seed: [u8; 32],
    defence: Option<(
        &mut super::super::AdmittedSession,
        oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
    )>,
) -> TestResult {
    let key = crate::content::ProductionKey::new(KEY).map_err(debug)?;
    let raid = catalogue
        .get(&key)
        .ok_or("Salgadora source raid is missing")?;
    assert!(raid.active);
    let CatalogueSchedule::Calendar {
        window: Some(window),
        interval_ms: Some(interval),
        repeat: true,
    } = raid.schedule
    else {
        return Err("Salgadora requires a recurring calendar".into());
    };
    assert_eq!(i64::from(interval), INTERVAL);
    let firing = id(91);
    let definition = raid.select(seed, firing).map_err(debug)?.definition;
    assert_eq!(definition.waves.len(), 2);
    let later = i64::from(definition.waves[1].delay_ms);
    assert!(later > 0);
    let cleanup_after = i64::from(
        definition
            .despawn_after_ms
            .ok_or("Salgadora retreat deadline")?,
    );
    let content = owner.runtime.lock().await.content_pin().clone();
    let start = 1_780_315_200_000_i64;
    sqlx::query(
        "INSERT INTO game_world_reset_epochs(
            world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,
            frame_digest,calendar,calendar_revision,activated_at,reset_month)
         VALUES(encode($1,'hex')::uuid,1,$2,'salgadora-map',$3,$4,$5,
                'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp($6),'2026-06')",
    )
    .bind(owner.world_id.as_bytes().as_slice())
    .bind(seed.as_slice())
    .bind(content.server_artifact_digest().as_slice())
    .bind(content.client_artifact_digest().as_slice())
    .bind(content.frame_binding_digest().as_slice())
    .bind(start / 1000)
    .execute(&harness.pool)
    .await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(owner.world_id.as_bytes().as_slice())
        .execute(&harness.pool)
        .await?;
    let mut request = RaidSchedulerCheck {
        world: owner.world_id,
        channel: owner.channel_id,
        generation: ScopeOwnershipGeneration::new(1).map_err(debug)?,
        reset_epoch: 1,
        now_ms: start,
        bundle_digest: seed,
        candidates: vec![RaidScheduleCandidate {
            key: key.clone(),
            definition,
            eligible: true,
            calendar: None,
            firing_id: firing,
            global_margin_ms: 0,
            lua: None,
            defeat_gate: None,
            calendar_window: Some(CalendarRaidScheduleCandidate {
                window: window.window(),
                cadence: CalendarRaidCadence::Interval {
                    interval_ms: interval,
                    repeat: true,
                },
            }),
        }],
    };
    assert!(
        harness
            .root
            .check_raid_schedules(owner.character, &harness.node, request.clone())
            .await?
            .firings
            .is_empty()
    );
    request.now_ms += INTERVAL;
    let admitted = harness
        .root
        .check_raid_schedules(owner.character, &harness.node, request.clone())
        .await?;
    assert_eq!(
        admitted.firings.len(),
        1,
        "the World admits one scheduled defence"
    );

    let mut progress = RaidEffectProgress::default();
    owner
        .drive_raid_firing(firing, &key, catalogue, seed, request.now_ms, &mut progress)
        .await
        .map_err(|()| "drive Salgadora warning and first wave")?;
    let first = live_creatures(owner, firing).await?;
    assert_eq!(
        first,
        [
            "oteryn:creature.moonspawn_blightspitter",
            "oteryn:creature.moonspawn_blightspitter",
            "oteryn:creature.moonspawn_oozecrown",
            "oteryn:creature.moonspawn_oozecrown",
        ]
    );
    owner
        .drive_raid_firing(
            firing,
            &key,
            catalogue,
            seed,
            request.now_ms + later - 1,
            &mut progress,
        )
        .await
        .map_err(|()| "drive before Juggernaut wave")?;
    assert_eq!(live_creatures(owner, firing).await?, first);
    owner
        .drive_raid_firing(
            firing,
            &key,
            catalogue,
            seed,
            request.now_ms + later,
            &mut progress,
        )
        .await
        .map_err(|()| "drive Juggernaut wave")?;
    let second = live_creatures(owner, firing).await?;
    assert_eq!(second.len(), 5);
    assert_eq!(
        second
            .iter()
            .filter(|name| name.as_str() == JUGGERNAUT)
            .count(),
        1
    );
    owner
        .drive_raid_firing(
            firing,
            &key,
            catalogue,
            seed,
            request.now_ms + later,
            &mut progress,
        )
        .await
        .map_err(|()| "replay Juggernaut wave")?;
    assert_eq!(live_creatures(owner, firing).await?, second);
    let placed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_world_raid_creature_placements
         WHERE firing_id=encode($1,'hex')::uuid AND placed",
    )
    .bind(firing.as_slice())
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(placed, 5);
    if let Some((admitted, mayor)) = defence {
        super::defence::defend(owner, admitted, harness, mayor, firing).await?;
    }

    owner
        .drive_raid_firing(
            firing,
            &key,
            catalogue,
            seed,
            request.now_ms + later + cleanup_after,
            &mut progress,
        )
        .await
        .map_err(|()| "drive the scheduled retreat")?;
    assert!(live_creatures(owner, firing).await?.is_empty());
    request.now_ms += INTERVAL;
    request.candidates[0].firing_id = id(92);
    assert_eq!(
        harness
            .root
            .check_raid_schedules(owner.character, &harness.node, request)
            .await?
            .firings
            .len(),
        1,
        "Salgadora can defend again thirty minutes later",
    );
    Ok(())
}

async fn live_creatures(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    firing: [u8; 16],
) -> TestResult<Vec<String>> {
    let runtime = owner.runtime.lock().await;
    let mut creatures = Vec::new();
    for status in runtime.raid_creatures(firing).map_err(debug)? {
        if !status.alive {
            continue;
        }
        let RaidSpawnOutcome::Placed(actor) = status.outcome else {
            return Err("an alive raid creature must have a placed runtime actor".into());
        };
        let snapshot = runtime.companion_snapshot(actor).map_err(debug)?;
        creatures.push(snapshot.state.policy.definition_key.clone());
    }
    creatures.sort_unstable();
    Ok(creatures)
}
