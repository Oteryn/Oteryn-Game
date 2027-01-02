//! Bounded current-world trial predicates; no counter or command grants clearance.

use crate::foundation::ChannelRuntimeV1;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native;
use oteryn_gameplay_quests::quest::world_callbacks;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;

pub fn area_is_clear(runtime: &ChannelRuntimeV1, callback: &Callback) -> bool {
    let Some(area) = &callback.effects.clear_area else {
        return true;
    };
    clear_complete(runtime, area)
}

pub fn clear_complete(runtime: &ChannelRuntimeV1, area: &world_callbacks::ClearArea) -> bool {
    candidates_clear(runtime, area, runtime.current_live_creature_census())
}

#[cfg(any(test, feature = "test-support"))]
pub fn clear(runtime: &ChannelRuntimeV1, area: &world_callbacks::ClearArea, limit: usize) -> bool {
    candidates_clear(
        runtime,
        area,
        runtime.current_live_creature_candidates(limit),
    )
}

pub fn candidates_clear(
    runtime: &ChannelRuntimeV1,
    area: &world_callbacks::ClearArea,
    candidates: Result<Vec<crate::foundation::ExactActorRef>, crate::foundation::CarrierError>,
) -> bool {
    if area.creatures.iter().any(|key| {
        !runtime
            .companion_policy(key)
            .is_ok_and(|policy| policy.definition_key == *key)
    }) {
        return false;
    }
    let Ok(actors) = candidates else {
        return false;
    };
    actors.into_iter().all(|actor| {
        let Some(position) = runtime
            .read_actor_position(actor)
            .ok()
            .and_then(|snapshot| native(snapshot.position()))
        else {
            return false;
        };
        if !area.contains(world_callbacks::Position {
            x: position.x,
            y: position.y,
            floor: position.floor,
        }) {
            return true;
        }
        runtime
            .creature_spell_target_atom(actor)
            .is_ok_and(|identity| !area.creatures.contains(&identity))
    })
}
