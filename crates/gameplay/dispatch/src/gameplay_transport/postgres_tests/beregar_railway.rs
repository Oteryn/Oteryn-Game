//! Beregar's exact gap and tunnel selectors through the normal STEP owner.
use super::{TestResult, quest_world_callbacks_fixtures};

#[test]
fn beregar_gap_and_tunnel_use_native_step_selectors() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("beregar-railway", || {
        for suffix in ["the_hidden_city_of_beregar/gap", "the_hidden_city_of_beregar/tunnel"] {
            let callback = quest_world_callbacks_fixtures::callback(suffix)?;
            quest_world_callbacks_fixtures::stateless_scenario(
                suffix,
                callback.selector.position.ok_or("Beregar entry")?,
                callback.teleport.ok_or("Beregar landing")?,
            )?;
        }
        Ok(())
    })
}

use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::foundation::{CharacterId, CharacterLease};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_world::map::view::MapFacts;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Offering, Position};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};
use std::num::NonZeroU64;
use super::fixture::{Harness, debug};
use super::{AdmittedSession, ComposedFreshAdmission};

const FOUNDATION: &str = "the_hidden_city_of_beregar/bridge-foundation";

#[test]
fn beregar_foundation_debits_materials_only_when_scene_can_publish() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("beregar-foundation", || {
        let callback = quest_world_callbacks_fixtures::callback(FOUNDATION)?;
        quest_world_callbacks_fixtures::scenario(
            FOUNDATION,
            callback.selector.position.ok_or("bridge placement")?,
            false,
        )
    })
}

pub(super) async fn exercise_foundation(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    harness: &Harness,
    fence: CurrentCharacterGameplayFence,
    callback: &Callback,
    position: Position,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("Beregar actor")?;
    owner.runtime.lock().await.bind_attacker_lease(
        actor,
        admitted.game_session_id,
        CharacterLease::new(
            CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
            fence.character_lease_generation,
        ).map_err(debug)?,
    ).map_err(debug)?;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(), &[4, 6, 11, 15, 18],
        ).ok_or("carried use capabilities")?;

    let tool = &callback.item_on_target.as_ref().ok_or("bridge hammer")?.item;
    let make = |item: &str| Offering { position, item: item.into(), count: 1 };
    quest_world_callbacks_fixtures::input_item(owner, fence.item_fence(), &make(tool), 951, true).await?;
    let reference = owner.active_generation.and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|i| i.definition_ref("Item", tool, "definition-r1")).ok_or("hammer definition")?;
    let key = oteryn_world_bundle::bundle::placement_key(
        position.floor, position.x, position.y,
        u8::try_from(callback.selector.ordinal.ok_or("foundation ordinal")?)?,
    ).ok_or("foundation key")?;
    let map = owner.bundle_map().ok_or("bridge map")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(NonZeroU64::new(3).ok_or("hammer handle")?),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
            placement,
            expected_revision: map.facts.object_revision(key),
        })),
        use_with_position: None,
    }).map_err(debug)?;

    let mut sequence = 952;
    let mut quantities = callback.effects.carried_inputs.iter().flat_map(|material| {
        std::iter::repeat_n(material.item.as_str(), usize::from(material.count))
    });
    let last = quantities.next().ok_or("foundation materials")?;
    for material in quantities {
        quest_world_callbacks_fixtures::input_item(
            owner, fence.item_fence(), &make(material), sequence, true,
        ).await?;
        sequence += 1;
    }
    let consumed = || sqlx::query_scalar::<_, i64>("SELECT COALESCE(sum(quantity), 0) FROM game_quest_callback_consumptions")
        .fetch_one(&harness.pool);
    let command = admitted.continuity.next_command_id;
    let (next, status, _) = super::item_craft_fixtures::exchange(
        owner, *admitted, command, &payload, Some(reference),
    ).await?;
    *admitted = next;
    assert_eq!(status, UseDisposition::Rejected);
    assert_eq!(consumed().await?, 0);
    assert_eq!(owner.bundle_map().ok_or("bridge map")?.facts.object_revision(key), 0);

    quest_world_callbacks_fixtures::input_item(
        owner, fence.item_fence(), &make(last), sequence, true,
    ).await?;
    owner.clock_origin -= std::time::Duration::from_secs(2);
    let command = admitted.continuity.next_command_id;
    let (next, status, _) = super::item_craft_fixtures::exchange(
        owner, *admitted, command, &payload, Some(reference),
    ).await?;
    *admitted = next;
    assert_eq!(status, UseDisposition::Committed);
    assert_eq!(consumed().await?,
        callback.effects.carried_inputs.iter().map(|material| i64::from(material.count)).sum::<i64>());
    assert!(owner.bundle_map().ok_or("bridge map")?.facts.base_hidden(key));
    assert_eq!(owner.bundle_map().ok_or("bridge map")?.facts.object_revision(key), 1);
    Ok(())
}
