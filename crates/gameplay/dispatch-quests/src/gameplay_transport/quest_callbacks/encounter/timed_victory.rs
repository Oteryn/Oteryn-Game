//! Keep victory on the expiring visit, independent of corpse decay and add deaths.
use super::{EncounterVisit, ExactActorRef, MovementLocalPosition, room_contains};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::callbacks;

fn objective(visit: &EncounterVisit) -> Option<(ExactActorRef, &str)> {
    let slot = visit.room.visit_timeout?.victory_index?;
    Some((
        *visit.creatures.get(slot)?,
        visit.room.monsters.get(slot)?.creature.as_str(),
    ))
}

pub(super) fn record(
    visit: &mut EncounterVisit,
    target: ExactActorRef,
    creature: &str,
    at: MovementLocalPosition,
) {
    if objective(visit) == Some((target, creature))
        && room_contains(&visit.room, at)
        && !visit.defeated.contains(&target)
    {
        visit.defeated.push(target);
    }
}

pub(super) fn earned(visit: &EncounterVisit, source: &str, quest: &str) -> bool {
    objective(visit).is_some_and(|(actor, _)| visit.defeated.contains(&actor))
        && callbacks().iter().any(|entry| {
            entry.key == source
                && entry.quest == quest
                && entry.effects.encounter.as_ref() == Some(&visit.room)
        })
}
