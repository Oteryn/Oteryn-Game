//! Source-path observation ports; they cannot create a callback or a timer.
use super::*;

pub(super) fn after_effect(
    states: &mut ChannelSpellStates,
    effect: GreedEffect,
) -> Result<Option<Arc<tokio::sync::Notify>>, ()> {
    let retention = &mut states.soul_war_callbacks.greed_work;
    let pending = retention.pending.as_mut().ok_or(())?;
    pending.committed = pending.committed.checked_add(1).ok_or(())?;
    if retention.pause_after_spawn.as_ref().is_some_and(|(key, _)| {
        matches!(effect, GreedEffect::SpawnMonster { creature_key, .. } if creature_key == *key)
    })
    {
        return Ok(retention
            .pause_after_spawn
            .take()
            .map(|(_, notify)| notify));
    }
    if matches!(effect, GreedEffect::PlayerHealthLoss { .. }) {
        return Ok(retention.pause_after_health.take());
    }
    Ok(None)
}

pub(super) fn before_think(
    states: &mut ChannelSpellStates,
    occurrence: ThinkOccurrence,
) -> Option<Arc<tokio::sync::Notify>> {
    let pending = &mut states.soul_war_callbacks.greed_work.pause_before_think;
    if pending
        .as_ref()
        .is_some_and(|(actor, _)| *actor == occurrence.actor)
    {
        pending.take().map(|(_, notify)| notify)
    } else {
        None
    }
}
