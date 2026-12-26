//! A settled Timira encounter leaves her peaceful native NPC in the arena.
use crate::combat::CapturedRewardPrincipal;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use crate::gameplay_transport::actor_spell::ChannelSpellStates;

use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timira::Finale;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timira::Ending;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timira::TIMIRA_VICTORY;

pub(super) const FIGHT: &str = "oteryn:quest-callback/authored-within-the-tides/timira-fight";

pub(in crate::gameplay_transport) fn note_death(
    states: &ChannelSpellStates,
    runtime: &mut ChannelRuntimeV1,
    target: ExactActorRef,
    lethal: CapturedRewardPrincipal,
    now: u64,
) {
    let Ok(mut ending) = states.timira_ending.lock() else {
        return;
    };
    let Some(ending) = ending.as_mut() else {
        return;
    };
    if ending.scope != runtime.encounter_owner_scope()
        || ending.boss != target
        || ending.finale.is_some()
        || !ending.party.contains(&(lethal.actor, lethal.session))
        || !runtime
            .bound_attacker_lease(lethal.actor, lethal.session)
            .is_ok_and(|lease| lease.generation() == lethal.lease_generation)
        || runtime
            .borrow_combat_death()
            .committed_lethal_receipt(target)
            .is_err()
    {
        return;
    }
    let Ok(snapshot) = runtime.companion_snapshot_including_dead(target) else {
        return;
    };
    let Some(until) = now.checked_add(TIMIRA_VICTORY.leave_us) else {
        return;
    };
    ending.finale = Some(Finale {
        until,
        position: snapshot.position,
        npc: None,
    });
    // Transform at the lethal receipt while the actor still owns the death tile.
    // Owner ticks retry a blocked placement and own the one-minute departure.
    ending.expire(runtime, now);
    states.owner_wake.notify_one();
}

pub(super) fn tick(
    states: &ChannelSpellStates,
    runtime: &mut ChannelRuntimeV1,
    now: u64,
) -> Option<(ExactActorRef, u64)> {
    let Ok(mut ending) = states.timira_ending.lock() else {
        return None;
    };
    let visit = ending.as_mut()?;
    let scope = runtime.encounter_owner_scope();
    if visit.scope.0 != scope.0 {
        return None;
    }
    if visit.scope != scope {
        *ending = None;
        return None;
    }
    let leave_at = visit
        .finale
        .as_ref()
        .map(|finale| (visit.boss, finale.until));
    if visit.expire(runtime, now) {
        *ending = None;
    }
    leave_at
}
