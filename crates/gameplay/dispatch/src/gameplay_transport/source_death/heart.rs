//! The copied Outburst HeartBossDeath: transform the current vortex, then its room players.
use super::*;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::heart::HeartAction;

pub(super) fn publish_vortex(
    heart: &HeartAction,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> Result<(), ()> {
    oteryn_gameplay_dispatch_monsters::gameplay_transport::source_death::heart::publish_vortex(
        heart,
        &owner.monsters(),
    )
}

pub(super) async fn execute(
    heart: &HeartAction,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    action: &PreparedSourceDeathAction,
) -> Result<(), super::KillDrainError> {
    oteryn_gameplay_dispatch_monsters::gameplay_transport::source_death::heart::execute(
        heart,
        &owner.monsters(),
        action,
    )
    .await
}

pub(super) async fn refresh_after_release(
    heart: &HeartAction,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) {
    // Retain the normal refresh retry before the first await, including
    // recipients not yet reached if this detached turn is cancelled.
    for player in &heart.players {
        owner.schedule_quest_refresh(player.recipient.session);
    }
    for player in &heart.players {
        owner
            .refresh_quest_session(player.recipient.session, false)
            .await;
    }
}
