//! Field entry and residual ticks use the actual native creature store/HP owner.

use crate::foundation::ChannelRuntimeV1;

/// Removes a summon that a tick killed: Crystal gives it no body and nobody a reward. The death of
/// a familiar waits for its own owner.
pub fn remove_dead_summon(runtime: &mut ChannelRuntimeV1, actor: crate::foundation::ExactActorRef) {
    let Ok(dead) = runtime.companion_snapshot_including_dead(actor) else {
        return;
    };
    let Some(master) = dead
        .state
        .master
        .filter(|_| !dead.state.policy.is_familiar && dead.health <= 0)
    else {
        return;
    };
    // Refused while its master has left: the end of the master removes it.
    let _ = runtime.despawn_companion(master.actor, master.session, &dead);
}
