use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::{Harness, debug},
};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Offering, Position};
use oteryn_gameplay_world::map::view::MapFacts;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};

pub(super) const NAME: &str = "liquid-black-seashell";
pub(super) const SHELL: Position = Position { x: 33464, y: 31316, floor: -13 };
pub(super) const START: Position = Position { x: 33465, y: 31317, floor: -13 };

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use crate::map::overlay::TilePos;
    super::source_world_crop::world(
        TilePos { x: SHELL.x, y: SHELL.y, floor: SHELL.floor },
        TilePos { x: START.x, y: START.y, floor: START.floor },
        TilePos { x: START.x, y: START.y, floor: START.floor },
        native,
    )
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    callback: &Callback,
    lost_ack: bool,
) -> TestResult {
    use crate::foundation::{CharacterId, CharacterLease};
    let fence = owner.current_quest_fence(admitted.game_session_id)
        .await.map_err(debug)?.ok_or("seashell fence")?;
    let actor = admitted.runtime_actor.ok_or("seashell actor")?;
    owner.runtime.lock().await.bind_attacker_lease(
        actor,
        admitted.game_session_id,
        CharacterLease::new(CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                            fence.character_lease_generation).map_err(debug)?,
    ).map_err(debug)?;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(), &[4, 6, 11, 15, 18],
        ).ok_or("seashell capabilities")?;

    let tool = callback.item_on_target.as_ref().ok_or("seashell paid use")?;
    super::quest_world_callbacks_fixtures::input_item(
        owner, fence.item_fence(),
        &Offering { position: START, item: tool.item.clone(), count: tool.count },
        951, true,
    ).await?;
    let source = owner.active_generation.and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|i| i.definition_ref("Item", &tool.item, "definition-r1"))
        .ok_or("Drowned Library key definition")?;
    let (key, payload) = {
        let map = owner.bundle_map().ok_or("seashell map")?;
        let tile = map.overlay.base().tile(SHELL.x, SHELL.y, SHELL.floor).ok_or("seashell tile")?;
        let key = (0..tile.depths().iter().filter(|depth| **depth == 0).count())
            .filter_map(|ordinal| oteryn_world_bundle::bundle::placement_key(
                SHELL.floor, SHELL.x, SHELL.y, u8::try_from(ordinal).ok()?,
            ))
            .find(|key| super::super::super::quest_callbacks::matches(map, callback, *key))
            .ok_or("live callback did not match pinned bookcase")?;
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(source),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                placement,
                expected_revision: map.facts.object_revision(key),
            })),
            use_with_position: None,
        }).map_err(debug)?;
        (key, payload)
    };

    let command = admitted.continuity.next_command_id;
    if lost_ack {
        owner.states.quest_callbacks.interrupt_after_commit
            .store(true, std::sync::atomic::Ordering::Release);
    }
    let result = super::item_craft_fixtures::exchange(owner, *admitted, command, &payload, Some(source)).await;
    let before = snapshot(h, callback).await?;
    if lost_ack {
        assert!(result.is_err(), "the committed response was interrupted");
        assert!(owner.has_pending_quest_callback(admitted.game_session_id));
        assert!(owner.reconcile_quest_callbacks(admitted.game_session_id).await);
        assert!(!owner.has_pending_quest_callback(admitted.game_session_id));
        assert_eq!(snapshot(h, callback).await?, before);
    } else {
        let (_, disposition, _) = result?;
        assert_eq!(disposition, UseDisposition::Committed);
    }
    let (receipts, consumed, ticket, minted) = before;
    assert_eq!((receipts, consumed), (1, i64::from(tool.count)));
    let ticket = ticket.ok_or("missing durable roll")?;
    let outcome = callback.effects.reward_draw.as_ref()
        .and_then(|draw| draw.outcome(ticket))
        .ok_or("unknown durable roll")?;
    assert_eq!(minted.as_deref(), outcome.reward.as_ref().map(|reward| reward.item.as_str()));
    let remaining: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances
         WHERE lifecycle=1 AND definition_production_key=$1",
    ).bind(&tool.item).fetch_one(&h.pool).await?;
    assert_eq!(remaining, 0);
    assert_eq!(owner.bundle_map().ok_or("seashell map")?.facts.object_revision(key), 0);
    Ok(())
}

async fn snapshot(h: &Harness, callback: &Callback) -> TestResult<(i64, i64, Option<i32>, Option<String>)> {
    Ok(sqlx::query_as(
        "SELECT
          (SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1),
          (SELECT coalesce(sum(quantity),0)::bigint FROM game_quest_callback_consumptions WHERE transition_key=$1),
          (SELECT (convert_from(proof,'UTF8')::jsonb->>'reward_roll')::integer
           FROM game_quest_callback_consumptions WHERE transition_key=$1),
          (SELECT i.definition_production_key FROM game_reward_claim_mint_receipts m
           JOIN game_item_instances i USING(item_instance_id)
           JOIN game_character_quest_receipts q ON q.cause_id=m.game_session_id
              AND q.cause_ordinal=m.command_id AND q.character_id=m.character_id
           WHERE q.transition_key=$1)",
    ).bind(&callback.key).fetch_one(&h.pool).await?)
}
