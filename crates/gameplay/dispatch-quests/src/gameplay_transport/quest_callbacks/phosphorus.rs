//! The first Phosphorus encounter reacts to actual Rival deaths on the five native pedestals.

pub mod hazards;

use crate::combat::CapturedRewardPrincipal;
use crate::content::NativeEntryMovementCells;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::phosphorus::rematches::Battle;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::phosphorus::{
    PASSAGES, Trial, admits_arena,
};

pub fn note_death(
    states: &ChannelSpellStates,
    runtime: &mut ChannelRuntimeV1,
    target: ExactActorRef,
    principal: CapturedRewardPrincipal,
    now: u64,
) {
    if !runtime
        .bound_attacker_lease(principal.actor, principal.session)
        .is_ok_and(|lease| lease.generation() == principal.lease_generation)
    {
        return;
    }
    let Ok(mut trial) = states.phosphorus_trial.lock() else {
        return;
    };
    if let Some(trial) = trial.as_mut()
        && trial.scope == runtime.encounter_owner_scope()
        && trial
            .participants
            .contains(&(principal.actor, principal.session))
        && trial.note_death(runtime, target, now)
    {
        states.owner_wake.notify_one();
    }
}

pub fn next_due(states: &ChannelSpellStates, runtime: &ChannelRuntimeV1) -> Option<u64> {
    let slot = states.phosphorus_trial.lock().ok()?;
    slot.as_ref()
        .filter(|trial| trial.scope == runtime.encounter_owner_scope())
        .map(Trial::next_due)
}

pub fn allows_step(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    callback: &str,
    now: u64,
) -> bool {
    if Battle::from_passage(callback).is_none() && callback != PASSAGES[3].0 {
        return true;
    }
    states.phosphorus_trial.lock().is_ok_and(|slot| {
        slot.as_ref()
            .is_some_and(|trial| trial.permits(runtime, (actor, session), callback, now))
    })
}

pub fn note_arrival(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    player: (ExactActorRef, GameSessionId),
    callback: &str,
    now: u64,
) {
    if callback == PASSAGES[3].0 {
        crate::gameplay_transport::quest_callbacks::phosphorus::hazards::clear(
            runtime, states, player.0, player.1,
        );
        return;
    }
    let Some(battle) = Battle::from_passage(callback) else {
        return;
    };
    let Ok(mut trial) = states.phosphorus_trial.lock() else {
        return;
    };
    if let Some(trial) = trial.as_mut()
        && trial.permits(runtime, player, callback, now)
        && runtime
            .read_actor_position(player.0)
            .is_ok_and(|at| battle.admits(at.position()))
        && !trial.arrivals[battle.index()].contains(&player)
    {
        trial.arrivals[battle.index()].push(player);
        trial.next_due = now;
        states.owner_wake.notify_one();
    }
}

pub fn tick_owned(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    map: &BundleMap,
    cells: &NativeEntryMovementCells,
    now: u64,
) {
    let Ok(slot) = states.phosphorus_trial.get_mut() else {
        return;
    };
    let Some(mut trial) = slot.take() else {
        return;
    };
    let scope = runtime.encounter_owner_scope();
    if trial.scope.0 != scope.0 || trial.world != map.overlay.base().digest() {
        *slot = Some(trial);
        return;
    }
    let retained = trial.participants.iter().any(|(actor, _)| {
        !states.is_dead(*actor)
            && runtime
                .read_actor_position(*actor)
                .is_ok_and(|at| admits_arena(at.position()))
    });
    if trial.scope != scope || trial.expires <= now || !retained {
        for &(actor, session) in &trial.participants {
            crate::gameplay_transport::quest_callbacks::phosphorus::hazards::clear(
                runtime, states, actor, session,
            );
        }
        trial.release(runtime, map);
    } else {
        trial
            .hazards
            .apply_curse_if_needed(runtime, states, map, cells, &trial.participants, now);
        trial.tick(runtime, states, map, cells, now);
        if let Ok(slot) = states.phosphorus_trial.get_mut() {
            *slot = Some(trial);
        }
    }
}
