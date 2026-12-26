use super::koshei::{relocate, step};
use super::*;
use crate::durability::raid_runner::CommittedRaidAction;
use crate::foundation::{
    CharacterId, CommandId, CommandRef, ExactActorRef, ScopeOwnershipGeneration,
};
use oteryn_gameplay_content::content::ProductionKey;
use oteryn_gameplay_encounter_rules::raid::{RaidCatalogue, SelectedRaid};
use oteryn_gameplay_entities::RaidSpawnOutcome;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::world_spatial::StepDirection::{North, South, West};

pub(in super::super) const JOURNEY: &str = "q115/chakoya-iceberg/s2/crossing";
pub(in super::super) const CROSSING: Position = Position {
    x: 32621,
    y: 32586,
    floor: -7,
};
const COAST: Position = Position {
    x: 32622,
    ..CROSSING
};
const LANDING: Position = Position {
    x: 32620,
    y: 32556,
    floor: -6,
};

pub(in super::super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::super::l6_world_pickups_fixtures::{ExpectedTile, NativeCrop, native_scene};
    let interior = NativeCrop {
        bytes: include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/world/placements/region-z06-x127-y127.b3"
        )),
        region: (6, 127, 127),
        bounds: (32609, 32547, 32624, 32560),
        start: (LANDING.x, LANDING.y),
        expected: vec![ExpectedTile {
            position: (LANDING.x, LANDING.y),
            ids: vec![799],
            counted_entry: None,
        }],
    };
    native_scene(native, vec![interior, iceberg_entry::crop()], &[])
}

pub(in super::super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("iceberg player")?;
    let session = admitted.game_session_id;
    use super::super::quest_world_callbacks_fixtures::local as at;
    step(owner, admitted, 1, North).await?; // survey
    step(owner, admitted, 2, South).await?;
    step(owner, admitted, 3, West).await?; // no current firing
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        at(COAST)
    );

    let key = ProductionKey::new("raid:porthope.chakoya_iceberg").map_err(debug)?;
    let firing = super::super::fixture::id(91);
    let digest = owner
        .bundle_map()
        .ok_or("iceberg map")?
        .overlay
        .base()
        .digest();
    let raid = RaidCatalogue::embedded().map_err(debug)?;
    let selected = raid
        .get(&key)
        .ok_or("iceberg raid")?
        .select(digest, firing)
        .map_err(debug)?;
    let fired = seed_firing(h, owner, &key, firing, digest, &selected).await?;
    owner.reset_epoch = 1;

    let generation = ScopeOwnershipGeneration::new(1).map_err(debug)?;
    let announce_at = fired + i64::from(selected.definition.announcements[0].delay_ms);
    let announcement = h
        .root
        .advance_raid_run(
            &h.node,
            firing,
            owner.channel_id,
            generation,
            selected.definition.clone(),
            announce_at,
        )
        .await?
        .ok_or("announcement")?;
    assert!(matches!(
        announcement.action,
        CommittedRaidAction::Announcement { .. }
    ));
    h.root
        .acknowledge_raid_effect(&h.node, announcement.identity, Vec::new(), announce_at)
        .await?;
    step(owner, admitted, 4, West).await?; // announcement is insufficient
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        at(COAST)
    );

    let wave_at = fired + i64::from(selected.definition.waves[0].delay_ms);
    let wave = h
        .root
        .advance_raid_run(
            &h.node,
            firing,
            owner.channel_id,
            generation,
            selected.definition.clone(),
            wave_at,
        )
        .await?
        .ok_or("wave")?;
    {
        // Channel boot installs these; raid placement refuses a creature without one.
        let mut runtime = owner.runtime.lock().await;
        owner
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .ok_or("native iceberg policy")?
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
    }
    let placements = owner
        .apply_raid_wave(&wave, &selected, digest)
        .await
        .map_err(|()| "raid placement")?
        .ok_or("raid wave parked")?;
    assert!(placements.iter().all(|placement| placement.placed));
    h.root
        .acknowledge_raid_effect(&h.node, wave.identity, placements, wave_at)
        .await?;
    step(owner, admitted, 5, West).await?;
    let crossed = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    if crossed != at(LANDING) {
        // Name each input of the refused crossing.
        let tracks: Vec<(String, i64)> = sqlx::query_as("SELECT track_key,value::bigint FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key LIKE '%chakoya%'")
            .bind(super::super::fixture::id(41).as_slice()).fetch_all(&h.pool).await?;
        let raid: String = sqlx::query_scalar("SELECT concat_ws(' ',
                'firing=' || (SELECT string_agg(concat_ws('/', state, reset_epoch, deadline_ms), ',') FROM game_world_raid_firings),
                'active_epoch=' || (SELECT string_agg(reset_epoch::text, ',') FROM game_world_reset_active),
                'run=' || (SELECT string_agg(concat_ws('/', state, owner_generation), ',') FROM game_world_raid_channel_runs),
                'placed=' || (SELECT count(*) FROM game_world_raid_creature_placements WHERE placed),
                'retiring=' || (SELECT count(*) FROM game_world_reset_jobs WHERE phase='RETIRING'),
                'now_ms=' || floor(extract(epoch FROM clock_timestamp())*1000)::bigint)")
            .fetch_one(&h.pool).await?;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .map(|fence| fence.item_fence().scope_ownership_generation.get());
        return Err(format!(
            "crossing refused at {crossed:?}: tracks={tracks:?} {raid} fence_generation={fence:?}"
        )
        .into());
    }

    assert!(owner.refresh_source_party_presence(actor, session).await);
    let targets = owner
        .runtime
        .lock()
        .await
        .raid_creatures(firing)
        .map_err(debug)?;
    assert_eq!(
        targets.len(),
        usize::from(selected.definition.waves[0].entries[0].count)
    );
    for (index, target) in targets.into_iter().enumerate() {
        let RaidSpawnOutcome::Placed(target) = target.outcome else {
            return Err("expected placed iceberg raider".into());
        };
        defeat(owner, admitted, target, 40 + u64::try_from(index)?).await?;
    }

    relocate(owner, actor, session, iceberg_chamber::START).await?;
    step(owner, admitted, 6, North).await?;
    assert_eq!(iceberg_chamber::counts(h).await?, (1, 1, 0));

    sqlx::query(
        "UPDATE game_world_raid_firings SET state=2 WHERE firing_id=encode($1,'hex')::uuid",
    )
    .bind(firing.as_slice())
    .execute(&h.pool)
    .await?;
    step(owner, admitted, 7, South).await?;
    step(owner, admitted, 8, West).await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        at(COAST)
    );

    let before = experience(h).await?;
    step(owner, admitted, 9, North).await?;
    step(owner, admitted, 10, South).await?;
    step(owner, admitted, 10, South).await?;
    assert_eq!(iceberg_chamber::counts(h).await?, (1, 1, 1));
    owner.refresh_quest_session(session, false).await;
    let finish = super::super::quest_world_callbacks_fixtures::callback(
        "q115/chakoya-iceberg/s4/record-patrol",
    )?;
    assert_eq!(
        experience(h).await? - before,
        finish.experience.ok_or("patrol XP")?
    );
    let mut journal_session = *admitted;
    let mut capabilities = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    capabilities.push(oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1);
    capabilities.sort_unstable();
    capabilities.dedup();
    journal_session.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            crate::gameplay_transport::connection::FreshAdmissionAuthority::offered_capabilities(
                owner,
            ),
            &capabilities,
        )
        .ok_or("iceberg journal capability")?;
    let description = super::super::quest_world_callbacks_fixtures::native_journal_description(
        owner,
        journal_session,
        "Chakoya Iceberg",
        "Record the patrol",
        true,
    )
    .await?;
    assert!(
        description.contains("recorded the completed iceberg patrol"),
        "{description}"
    );
    Ok(())
}

async fn experience(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT total_experience::bigint FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
        .bind(super::super::fixture::id(41).as_slice()).fetch_one(&h.pool).await?)
}

async fn seed_firing(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    key: &ProductionKey,
    firing: [u8; 16],
    digest: [u8; 32],
    selected: &SelectedRaid,
) -> TestResult<i64> {
    let pin = owner.runtime.lock().await.content_pin().clone();
    let world = owner.world_id.as_bytes().as_slice();
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint")
            .fetch_one(&h.pool)
            .await?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,'iceberg-test-map',$3,$4,$5,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')")
        .bind(world).bind(digest.as_slice()).bind(pin.server_artifact_digest().as_slice())
        .bind(pin.client_artifact_digest().as_slice()).bind(pin.frame_binding_digest().as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world)
        .execute(&h.pool)
        .await?;
    sqlx::query("INSERT INTO game_world_raid_schedules VALUES(encode($1,'hex')::uuid,$2,2,1,1,2,$4,$3,NULL,false)")
        .bind(world).bind(key.as_str()).bind(now).bind(now + 60_000).execute(&h.pool).await?;
    let last = selected
        .definition
        .waves
        .last()
        .ok_or("last iceberg wave")?
        .delay_ms;
    let lifetime = selected
        .definition
        .despawn_after_ms
        .ok_or("iceberg lifetime")?;
    sqlx::query("INSERT INTO game_world_raid_firings VALUES(encode($1,'hex')::uuid,$2,1,encode($3,'hex')::uuid,1,$4,$5,$6,1)")
        .bind(world).bind(key.as_str()).bind(firing.as_slice()).bind(now)
        .bind(now + i64::from(last) + i64::from(lifetime)).bind(digest.as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_raid_targets VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1)")
        .bind(firing.as_slice()).bind(owner.channel_id.as_bytes().as_slice()).execute(&h.pool).await?;
    Ok(now)
}

async fn defeat(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    target: ExactActorRef,
    nonce: u64,
) -> TestResult {
    use crate::foundation::runtime_actor_spell_types::{
        OwnerCombatBatch, OwnerCombatChange, OwnerCombatEffect, SpellOccurrenceBinding,
    };
    use crate::gameplay_transport::kill_reward::{DrainOutcome, KillSink, record_batch_kills};
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("iceberg death fence")?;
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native gameplay")?;
    let now = owner.owner_now();
    {
        let mut runtime = owner.runtime.lock().await;
        let creature = runtime.companion_snapshot(target).map_err(debug)?;
        let batch = OwnerCombatBatch {
            caster: admitted.runtime_actor.ok_or("raid player")?,
            attacker: CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
            current_lease_generation: fence.character_lease_generation,
            command: CommandRef::new(
                admitted.game_session_id,
                CommandId::new(nonce).map_err(debug)?,
            ),
            occurrence: SpellOccurrenceBinding {
                id: format!("iceberg-raid:{nonce}"),
                revisions: ["r1"; 5].map(str::to_owned),
            },
            binding: format!("iceberg-raid-lethal:{nonce}").into_bytes(),
            anchor: None,
            now_us: Some(now),
            now_ms: now.get() / 1000,
            effects: vec![OwnerCombatEffect {
                target,
                sub_ordinal: 0,
                change: OwnerCombatChange::Damage {
                    target_atom: runtime.creature_spell_target_atom(target).map_err(debug)?,
                    magnitude: creature.maximum_health,
                },
            }],
            deferred: None,
        };
        let staged = runtime.stage_spell_batch(&batch).map_err(debug)?;
        let receipt = runtime.commit_spell_batch(staged).map_err(debug)?;
        assert!(receipt.applied);
        let attack = owner.states.attack.lock().await;
        record_batch_kills(
            &mut runtime,
            KillSink {
                prey: None,
                activity: &[],
                queue: attack.kills(),
                rewards: native.reward_table(),
                charms: None,
            },
            &receipt,
            now.get() / 1000,
        );
        assert!(attack.kills().has_session(admitted.game_session_id));
    }
    assert_eq!(
        owner.drain_kill_rewards(admitted.game_session_id).await,
        DrainOutcome::Drained
    );
    Ok(())
}
