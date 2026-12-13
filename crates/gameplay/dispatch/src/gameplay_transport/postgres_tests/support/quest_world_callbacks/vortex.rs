use super::*;
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::quest_callbacks::temporary_portal::CARRIED_PORTALS;
use crate::map::{overlay::TilePos, view::MapFacts};
use oteryn_gameplay_quests::quest::world_callbacks::Offering;
use oteryn_protocol_oteryn::{
    world_object::UseDisposition,
    world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
        encode_step_intent,
    },
};
use std::sync::atomic::Ordering::Relaxed;

pub(super) async fn exercise(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    at: Position,
) -> TestResult {
    let rule = &CARRIED_PORTALS[0];
    let position = TilePos {
        x: at.x,
        y: at.y,
        floor: at.floor,
    };
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let fence = admitted.item_fence.ok_or("item fence")?;
    let index = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|g| g.item_index())
        .ok_or("Item index")?;
    let bell = index
        .definition_ref("Item", rule.item, "definition-r1")
        .ok_or("bell")?;
    let command = |command_id| UseCommand {
        game_session_id: fence.game_session_id,
        command_id,
        item_fence: Some(fence),
    };
    assert_ne!(
        owner
            .use_item_by_definition(actor, command(901), bell)
            .await
            .disposition,
        UseDisposition::Committed,
        "a player without a carried bell cannot open the vortex"
    );
    input_item(
        owner,
        fence,
        &Offering {
            position: at,
            item: rule.item.into(),
            count: 1,
        },
        90,
        true,
    )
    .await?;
    let clock = &owner.states.test_owner_time;
    clock.store(owner.owner_now().get() + 1, Relaxed);
    let inventory = owner
        .root
        .read_item_use_inventory(owner.character, owner.holder, fence)
        .await
        .map_err(debug)?;
    let bell_instance = inventory
        .backpack
        .iter()
        .flat_map(|pack| &pack.entries)
        .find(|entry| entry.item.definition.production_key == rule.item)
        .ok_or("carried bell instance")?
        .item
        .item_instance_id;
    let handle = ItemKey::Instance(bell_instance);
    assert_eq!(
        owner
            .use_item(actor, command(902), handle)
            .await
            .disposition,
        UseDisposition::Committed
    );
    let due = {
        let map = owner.bundle_map().ok_or("lake map")?;
        let items = map.facts.movement_items(position);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].facts.appearance_id, rule.portal.appearance);
        assert!(items[0].facts.bound);
        let step = map
            .facts
            .quest_portal_step(position, owner.owner_now().get())
            .ok_or("vortex")?;
        assert_eq!(step.action, Some(rule.portal.action));
        map.facts
            .next_movement_decay_time()
            .ok_or("vortex deadline")?
    };
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 15, 18],
        )
        .ok_or("STEP capabilities")?;
    for (id, direction) in [(1, StepDirection::West), (2, StepDirection::East)] {
        clock.fetch_add(1_000_000, Relaxed);
        if id == 2 {
            assert_eq!(
                owner
                    .use_item(actor, command(902), handle)
                    .await
                    .disposition,
                UseDisposition::Committed,
                "replay returns the original result"
            );
            assert_eq!(
                owner
                    .use_item_by_definition(actor, command(903), bell)
                    .await
                    .disposition,
                UseDisposition::NotPossible,
                "the area already has a live vortex"
            );
        }
        let reply = wire(
            owner,
            admitted,
            id,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            encode_step_intent(direction),
        )
        .await?;
        assert_eq!(
            decode_step_result(&reply).map_err(debug)?,
            StepDisposition::Moved
        );
    }
    let landed = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    assert_eq!(
        (landed.x, landed.y, landed.floor),
        (
            i32::from(rule.portal.destination.x),
            i32::from(rule.portal.destination.y),
            // Movement-local floors are the negated map floors.
            -i16::from(rule.portal.destination.floor)
        )
    );
    assert_eq!(
        super::super::qengine_voucher_stories_fixtures::quantity(h, 21554).await?,
        1
    );
    assert_eq!(
        owner
            .use_item_by_definition(actor, command(904), bell)
            .await
            .disposition,
        UseDisposition::NothingToUse,
        "the same coordinates on the landing floor cannot open a vortex",
    );
    let map = owner.bundle_map().ok_or("lake map")?;
    assert_eq!(map.facts.next_movement_decay_time(), Some(due));
    assert_eq!(map.facts.expire_movement_items(due - 1), 0);
    assert_eq!(map.facts.expire_movement_items(due), 1);
    assert!(map.facts.movement_items(position).is_empty());
    assert_eq!(map.facts.quest_portal_step(position, due), None);
    Ok(())
}
