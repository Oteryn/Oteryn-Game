//! Server-owned scheduled announcement; the player can observe, never activate it.

mod civic_board;

use crate::durability::character_progression::CharacterProgressionError;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::EVENT_SOURCES;
#[cfg(any(test, feature = "test-support"))]
use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::stall_commit;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;

/// None is an unknown/unavailable commit: disconnect without a terminal result.
pub type Reply = Option<Result<Vec<u8>, ()>>;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static STALL_QUERY_COMMIT: std::cell::Cell<bool>;
}

pub async fn query(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    command: UseCommand,
) -> Reply {
    let Some(fence) = command.item_fence else {
        return Some(Err(()));
    };
    if fence.game_session_id != command.game_session_id
        || fence.runtime_scope
            != crate::foundation::RuntimeScopeRefV1::channel(owner.world_id, owner.channel_id)
    {
        return Some(Err(()));
    }
    let query = owner.root.query_world_event(
        owner.character,
        owner.holder,
        fence,
        command.command_id,
        owner.reset_epoch,
    );
    #[cfg(any(test, feature = "test-support"))]
    let query = stall_commit(&STALL_QUERY_COMMIT, query);
    match query.await {
        Ok(bytes) => Some(Ok(bytes)),
        Err(CharacterProgressionError::Unavailable(_)) => None,
        Err(_) => Some(Err(())),
    }
}

pub fn memorial_feedback(names: &[String]) -> String {
    if names.is_empty() {
        return EVENT_SOURCES.empty.into();
    }
    let mut line = format!(
        "Golden Outfit commissioners: {}",
        names[..names.len().min(20)].join(", ")
    );
    if names.len() > 20 {
        line.push_str(", and others");
    }
    line.push('.');
    line
}

/// A native World Board is a static OTBM object. Resolve the pinned placement
/// before observing the current World changes and sending them through chat egress.
pub async fn use_board(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
    map: &crate::map::boot::BundleMap,
    target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
) -> Option<oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseOutcome> {
    use crate::map::view::MapFacts;
    use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseOutcome;
    use oteryn_protocol_oteryn::world_map::MapDefinition;
    use oteryn_protocol_oteryn::world_object::UseDisposition;

    let mut runtime = owner.runtime.lock().await;
    let source = oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapViewSource {
        overlay: &map.overlay,
        facts: &map.facts,
        content_generation: runtime.content_pin().client_artifact_digest(),
        reset_epoch: owner.reset_epoch,
    };
    let resolved =
        oteryn_gameplay_dispatch_core::gameplay_transport::world_map::resolve_map_target(
            &source,
            target,
            |_| None::<()>,
        )
        .ok()?;
    let pos = resolved.pos;
    let tile = map.overlay.base().tile(pos.x, pos.y, pos.floor)?;
    let (&id, _) = tile
        .ids()
        .iter()
        .zip(tile.depths())
        .filter(|(_, depth)| **depth == 0)
        .nth(usize::from(resolved.ordinal))?;
    let entry = map.facts.base_entry(pos, resolved.ordinal, id)?;
    let MapDefinition::Item(reference) = entry.definition else {
        return None;
    };
    let active = owner.active_generation.filter(|active| {
        active.identity().server_artifact_digest() == runtime.content_pin().server_artifact_digest()
    })?;
    let items = active.native_gameplay()?.item_index()?;
    // Crystal's world_board.lua registers 19236. The Fandom World Board
    // article identifies 19245 as the second orientation of the same object.
    let matches_item = |key: &str| {
        items
            .revision(key)
            .and_then(|revision| items.definition_ref("Item", key, revision))
            == Some(reference)
    };
    let civic = civic_board::matching(matches_item);
    let is_board = EVENT_SOURCES.boards.into_iter().any(matches_item);
    let memorial = (EVENT_SOURCES.memorial.0..=EVENT_SOURCES.memorial.1)
        .any(|id| matches_item(&format!("oteryn:item.tibia.i{id}")))
        .then_some(EVENT_SOURCES.quest);
    if (!is_board && memorial.is_none() && civic.is_none()) || entry.pickupable {
        return None;
    }
    if owner.states.spell_states.lock().await.is_dead(actor)
        || !runtime
            .player_control_facts(actor, command.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
    {
        return Some(UseOutcome::rejected());
    }
    let position = runtime
        .borrow_movement_position()
        .read(actor)
        .ok()?
        .position();
    let disposition = if !oteryn_gameplay_items::reach::within_reach(
        (position.x, position.y, i32::from(position.floor)),
        (
            i32::from(pos.x),
            i32::from(pos.y),
            i32::from(owner.runtime_floor(i16::from(pos.floor))),
        ),
    ) {
        UseDisposition::TooFar
    } else if !owner
        .states
        .world_gate
        .lock()
        .is_ok_and(|mut gate| gate.admit(actor, owner.clock_origin.elapsed()))
    {
        UseDisposition::Exhausted
    } else {
        drop(runtime);
        let Some(fence) = command.item_fence.filter(|fence| {
            fence.game_session_id == command.game_session_id
                && fence.runtime_scope
                    == crate::foundation::RuntimeScopeRefV1::channel(
                        owner.world_id,
                        owner.channel_id,
                    )
                && fence.runtime_scope == actor.runtime_scope()
                && fence.scope_ownership_generation == actor.scope_generation()
        }) else {
            return Some(UseOutcome::rejected());
        };
        let lines = if let Some(board) = civic {
            let Some(lines) = board.lines(owner, fence).await else {
                return Some(UseOutcome::rejected());
            };
            lines
        } else if let Some(quest) = memorial {
            let Ok(names) = owner
                .root
                .quest_memorial_names(owner.holder, fence, quest.into())
                .await
            else {
                return Some(UseOutcome::rejected());
            };
            vec![std::borrow::Cow::Owned(memorial_feedback(&names))]
        } else {
            let Ok(lines) = owner
                .root
                .world_board_announcements(owner.character, owner.holder, fence, owner.reset_epoch)
                .await
            else {
                return Some(UseOutcome::rejected());
            };
            lines
        };
        let runtime = owner.runtime.lock().await;
        if owner.states.spell_states.lock().await.is_dead(actor)
            || !runtime
                .player_control_facts(actor, command.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
            || runtime
                .read_actor_position(actor)
                .ok()
                .map(|read| read.position())
                != Some(position)
            || runtime.content_pin().client_artifact_digest() != source.content_generation
        {
            return Some(UseOutcome::rejected());
        }
        for line in lines {
            owner
                .states
                .chat
                .push_quest_feedback(command.game_session_id, &line);
        }
        UseDisposition::Committed
    };
    Some(UseOutcome {
        disposition,
        ..UseOutcome::rejected()
    })
}
