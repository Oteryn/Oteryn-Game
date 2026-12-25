use super::*;
use crate::content::ProductionKey;
use crate::durability::raid_schedule::{
    CalendarRaidScheduleCandidate, RaidScheduleCandidate, RaidSchedulerCheck,
};
use crate::gameplay_transport::{ComposedFreshAdmission, raid_live::RaidEffectProgress};
use oteryn_gameplay_encounter_rules::raid::{CatalogueSchedule, RaidCatalogue};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    callback: &Callback,
    trigger: Position,
    outside: bool,
) -> TestResult {
    let map = owner.bundle_map().ok_or("spring bundle map")?;
    let digest = map.overlay.base().digest();
    let revision = crate::map::overlay::map_revision(map.overlay.base());
    let pin = owner.runtime.lock().await.content_pin().clone();
    let at: i64 = sqlx::query_scalar(
        "SELECT extract(epoch FROM TIMESTAMPTZ '2027-04-16 10:00 Europe/Berlin')::bigint",
    )
    .fetch_one(&h.pool)
    .await?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,$3,$4,$5,$6,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp($7::double precision),'2027-04')")
        .bind(owner.world_id.as_bytes().as_slice()).bind(digest.as_slice()).bind(revision)
        .bind(pin.server_artifact_digest().as_slice()).bind(pin.client_artifact_digest().as_slice())
        .bind(pin.frame_binding_digest().as_slice()).bind(at).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(owner.world_id.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    owner.reset_epoch = 1;
    h.root
        .set_test_quest_clock(if outside { at - 1 } else { at })?;

    let ordinal =
        oteryn_world_bundle::bundle::placement_key(trigger.floor, trigger.x, trigger.y, 1)
            .ok_or("nest placement")?;
    let mut placement = digest.to_vec();
    placement.extend_from_slice(&ordinal.to_be_bytes());
    let payload = oteryn_protocol_oteryn::world_object::encode_use_intent(&WorldObjectTarget {
        placement,
        expected_revision: 0,
    })
    .map_err(debug)?;
    let result = wire(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        2,
        payload,
    )
    .await?;
    let actual = oteryn_protocol_oteryn::world_object::decode_use_result(&result).map_err(debug)?;
    let participants: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_world_change_hatch_participants")
            .fetch_one(&h.pool)
            .await?;
    if outside {
        assert_eq!(actual, UseDisposition::Rejected);
        assert_eq!(participants, 0);
        return Ok(());
    }
    assert_eq!(actual, UseDisposition::Committed);
    assert_eq!(participants, 1);

    let (raid, due): (String, i64) =
        sqlx::query_as("SELECT raid_key,ready_at_ms FROM game_world_change_hatches")
            .fetch_one(&h.pool)
            .await?;
    let catalogue = RaidCatalogue::embedded().map_err(debug)?;
    let key = ProductionKey::new(&raid).map_err(debug)?;
    let record = catalogue.get(&key).ok_or("native hatch raid")?;
    let CatalogueSchedule::Calendar {
        window: Some(window),
        interval_ms: Some(interval_ms),
        repeat,
    } = record.schedule
    else {
        return Err("calendar hatch adapter".into());
    };
    assert_eq!(due, at * 1000 + i64::from(interval_ms));
    let firing = id(91);
    let selected = record.select(digest, firing).map_err(debug)?;
    let mut request = RaidSchedulerCheck {
        world: owner.world_id,
        channel: owner.channel_id,
        generation: owner.runtime.lock().await.binding().scope_generation(),
        reset_epoch: 1,
        now_ms: at * 1000,
        bundle_digest: digest,
        candidates: vec![RaidScheduleCandidate {
            key: key.clone(),
            definition: selected.definition,
            eligible: true,
            calendar: None,
            firing_id: firing,
            global_margin_ms: 0,
            lua: None,
            defeat_gate: None,
            calendar_window: Some(CalendarRaidScheduleCandidate {
                window: window.window(),
                cadence: crate::durability::raid_schedule::CalendarRaidCadence::Interval {
                    interval_ms,
                    repeat,
                },
            }),
        }],
    };
    for time in [at * 1000, due - 1] {
        request.now_ms = time;
        let result = h
            .root
            .check_raid_schedules(owner.character, owner.holder, request.clone())
            .await?;
        assert!(result.firings.is_empty());
    }
    // The scheduler does not consume the cadence before an armed hatch is due.
    request.now_ms = due;
    let fired = h
        .root
        .check_raid_schedules(owner.character, owner.holder, request)
        .await?;
    assert_eq!(fired.firings, [(firing, key.clone())]);

    {
        let mut runtime = owner.runtime.lock().await;
        owner
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .ok_or("native hatchling policy")?
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
    }
    let reward = oteryn_gameplay_quests::quest::reward_callbacks::load()?
        .into_iter()
        .find(|reward| reward.quest == callback.quest && reward.completes)
        .ok_or("hatch reward callback")?;
    let [npc] = super::super::super::classic_quests_fixtures::install(
        owner,
        admitted,
        [reward.npc.as_str()],
    )
    .await?;
    let talk = super::super::super::qengine_rewards_fixtures::talk;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        talk(owner, admitted, npc, command, "hi").await?,
        NpcIntentDisposition::Ok
    );
    let keyword = reward.keywords.first().ok_or("hatch reward keyword")?;
    assert_eq!(
        talk(owner, admitted, npc, command + 1, keyword).await?,
        NpcIntentDisposition::Rejected
    );

    let mut progress = RaidEffectProgress::default();
    owner
        .drive_raid_firing(firing, &key, &catalogue, [7; 32], due, &mut progress)
        .await
        .map_err(|()| "native hatch placement")?;
    let placed: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM game_world_raid_creature_placements WHERE firing_id=encode($1,'hex')::uuid AND placed)")
        .bind(firing.as_slice()).fetch_one(&h.pool).await?;
    assert!(placed, "raid firing placed no creature at due {due}");

    h.root.advance_test_quest_clock(due / 1000 - at)?;
    assert_eq!(
        talk(owner, admitted, npc, command + 2, keyword).await?,
        NpcIntentDisposition::Ok
    );
    assert_eq!(
        talk(owner, admitted, npc, command + 3, keyword).await?,
        NpcIntentDisposition::Rejected
    );
    let completed: bool =
        sqlx::query_scalar("SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE quest_key=$1")
            .bind(&callback.quest)
            .fetch_one(&h.pool)
            .await?;
    let claims: i64 = sqlx::query_scalar("SELECT count(*) FROM game_world_change_hatch_claims")
        .fetch_one(&h.pool)
        .await?;
    let minted: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1")
        .bind(reward.give.ok_or("hatch reward item")?.item).fetch_one(&h.pool).await?;
    assert!(completed);
    assert_eq!((claims, minted), (1, 1));
    Ok(())
}
