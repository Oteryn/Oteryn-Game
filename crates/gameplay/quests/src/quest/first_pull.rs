//! One lever with two rows: a quest step that a character does once, and the boss fight that every
//! later pull starts. Crystal has a single script for both (heart_of_destruction/
//! actions_anomaly_lever.lua:1-39), so the state of the character says which row answers.
use super::world_callbacks::{ActorKind, Callback, EncounterPhase, Trigger};

/// The step of the pair, or `None` for rows that are no such pair.
#[must_use]
pub fn step<'a>(left: &'a Callback, right: &'a Callback) -> Option<&'a Callback> {
    let (step, fight) = if left.storage.is_empty() {
        (right, left)
    } else {
        (left, right)
    };
    let boss_room = fight.effects.encounter.as_ref().is_some_and(|encounter| {
        matches!(encounter.phase.as_ref(), Some(EncounterPhase::BossRoom(_)))
    });
    // The commit of the step must move its own stage, or the fight could never start.
    let closes = step.storage.iter().any(|stage| {
        !(stage.read_only || stage.preserve || stage.increment)
            && stage.set_if.is_none()
            && stage.add.is_none()
            && !(stage.minimum..=stage.maximum).contains(&stage.set)
    });
    (boss_room
        && closes
        && fight.storage.is_empty()
        && step.effects.encounter.is_none()
        && step.lever.is_some()
        && step.lever == fight.lever
        && step.quest == fight.quest
        && step.selector == fight.selector
        && [step, fight].into_iter().all(|row| {
            row.trigger == Trigger::Use
                && row.actor_kind == ActorKind::Player
                && row.item_on_target.is_none()
        }))
    .then_some(step)
}

/// Whether `callback` is a step whose lever also starts a fight. That lever never stays down for
/// good: the next character must be able to pull it too.
pub fn frees_lever<'a>(callback: &Callback, peers: impl IntoIterator<Item = &'a Callback>) -> bool {
    peers
        .into_iter()
        .any(|peer| step(callback, peer).is_some_and(|step| step.key == callback.key))
}

#[cfg(test)]
#[path = "first_pull_tests.rs"]
mod tests;
