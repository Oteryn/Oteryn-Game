use super::{TestResult, quest_world_callbacks_fixtures};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{AdmittedSession, FreshAdmissionAuthority},
};
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Offering};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};
use std::num::NonZeroU64;
use std::time::{Duration, Instant};

pub(super) const NAME: &str = "awaken-yakchal";

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &super::fixture::Harness,
    callback: &Callback,
) -> TestResult {
    let source = callback
        .selector
        .native
        .as_ref()
        .ok_or("native sarcophagus")?;
    let tool = callback.item_on_target.as_ref().ok_or("starlight")?;
    let ritual = callback.effects.shared_ritual.as_ref().ok_or("ritual")?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 15, 18],
        )
        .ok_or("capabilities")?;
    for mint in [901, 902] {
        quest_world_callbacks_fixtures::input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position: source.position,
                item: tool.item.clone(),
                count: tool.count,
            },
            mint,
            true,
        )
        .await?;
    }
    let map = owner.bundle_map().ok_or("map")?;
    let key = oteryn_world_bundle::bundle::placement_key(
        source.position.floor,
        source.position.x,
        source.position.y,
        source.ordinal,
    )
    .ok_or("placement key")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(NonZeroU64::new(3).ok_or("item handle")?),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
            placement,
            expected_revision: map.facts.object_revision(key),
        })),
        use_with_position: None,
    })
    .map_err(super::fixture::debug)?;
    let reference = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", &tool.item, "definition-r1"))
        .ok_or("starlight definition")?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("USE clock")?;
    let command = admitted.continuity.next_command_id;
    let seed = oteryn_gameplay_quests::quest::world_callbacks::SharedRitual::seed(
        actor.placement_identity(),
        session.as_bytes(),
        command,
    );
    let (next, first, _) =
        super::item_craft_fixtures::exchange(owner, *admitted, command, &payload, Some(reference))
            .await?;
    *admitted = next;
    assert_eq!(first, UseDisposition::Committed);
    let due = || {
        owner
            .states
            .quest_callbacks
            .next_encounter_due_us()
            .ok_or("ritual deadline")
    };
    let start = due()?;
    owner.drain_quest_encounter_deadlines().await;
    assert_eq!(due()?, start + u64::from(ritual.waves[1].delay_ms) * 1000);
    assert_eq!(count_creatures(owner, &ritual.first.creature).await?, 1);
    assert_eq!(count_creatures(owner, &ritual.waves[1].creature).await?, 0);
    let cooldown_command = admitted.continuity.next_command_id;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("cooldown clock")?;
    let (next, second, _) = super::item_craft_fixtures::exchange(
        owner,
        *admitted,
        cooldown_command,
        &payload,
        Some(reference),
    )
    .await?;
    *admitted = next;
    assert_eq!(second, UseDisposition::Occupied);
    let debits: i64 = sqlx::query_scalar("SELECT count(*) FROM game_quest_callback_consumptions")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(debits, i64::from(ritual.consumes(&seed)));
    for (index, wave) in ritual.waves.iter().enumerate().skip(1) {
        let deadline = start + u64::from(wave.delay_ms) * 1000;
        assert_eq!(
            owner.states.quest_callbacks.next_encounter_due_us(),
            Some(deadline)
        );
        owner.clock_origin = Instant::now()
            .checked_sub(Duration::from_micros(deadline))
            .ok_or("wave clock")?;
        owner.drain_quest_encounter_deadlines().await;
        let expected = ritual.positions(&seed, index as u8).count();
        let spawned = count_creatures(owner, &wave.creature).await?;
        assert!(spawned <= expected);
        assert_eq!(spawned == 0, expected == 0);
    }
    assert_eq!(
        owner.states.quest_callbacks.next_encounter_due_us(),
        Some(start + u64::from(ritual.cooldown_ms) * 1000),
    );
    Ok(())
}

async fn count_creatures(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    key: &str,
) -> TestResult<usize> {
    let runtime = owner.runtime.lock().await;
    Ok(runtime
        .current_live_creature_census()
        .map_err(super::fixture::debug)?
        .into_iter()
        .filter(|actor| {
            runtime
                .companion_snapshot(*actor)
                .is_ok_and(|native| native.state.policy.definition_key == key)
        })
        .count())
}
