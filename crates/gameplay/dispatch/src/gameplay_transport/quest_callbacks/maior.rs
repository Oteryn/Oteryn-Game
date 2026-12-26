//! Maior Domus uses the existing native summon, combat and encounter owners.
use crate::combat::CapturedRewardPrincipal;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_encounters::bosses::phase_controller::gates;
use oteryn_gameplay_quests::quest::make_believe::MAIOR_GUARDIAN;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::maior::Attempt;

pub(super) fn tick(states: &ChannelSpellStates, runtime: &mut ChannelRuntimeV1, now: u64) {
    let Ok(mut active) = states.maior_attempt.lock() else {
        return;
    };
    let Some(attempt) = active.as_mut() else {
        return;
    };
    if runtime.encounter_owner_scope() != attempt.scope {
        return;
    }
    if !runtime.contains_live_creature(attempt.boss) {
        *active = None;
        return;
    }
    let positions = attempt
        .party
        .iter()
        .map(|&(actor, session)| {
            (!states.is_dead(actor))
                .then_some(())
                .and_then(|()| {
                    runtime
                        .positioned_player_for_session(session)
                        .ok()
                        .flatten()
                })
                .filter(|(current, _)| *current == actor)
                .map(|(_, at)| at.position())
        })
        .collect::<Option<Vec<_>>>();
    let mut charges = attempt.charges.clone();
    let protected = !charges.tick(positions.as_deref().unwrap_or_default(), now);
    if protected != attempt.protected {
        let transition = if protected {
            gates::protect(runtime, &[attempt.boss])
        } else {
            gates::unprotect(runtime, &[attempt.boss])
        };
        if transition.is_err() {
            return;
        }
        attempt.protected = protected;
    }
    attempt.charges = charges;
    attempt.heal_near_guardian(runtime, now);
}

pub(in crate::gameplay_transport) fn note_guardian_death(
    states: &ChannelSpellStates,
    runtime: &mut ChannelRuntimeV1,
    target: ExactActorRef,
    lethal: CapturedRewardPrincipal,
) {
    let Ok(mut active) = states.maior_attempt.lock() else {
        return;
    };
    let Some(attempt) = active.as_mut() else {
        return;
    };
    if runtime.encounter_owner_scope() != attempt.scope
        || !attempt.party.contains(&(lethal.actor, lethal.session))
        || runtime.native_summon_master(target) != Some(attempt.boss)
        || !runtime
            .companion_snapshot_including_dead(target)
            .is_ok_and(|snapshot| snapshot.state.policy.definition_key == MAIOR_GUARDIAN)
        || runtime
            .borrow_combat_death()
            .committed_lethal_receipt(target)
            .is_err()
        || !runtime
            .bound_attacker_lease(lethal.actor, lethal.session)
            .is_ok_and(|lease| lease.generation() == lethal.lease_generation)
        || attempt.scored.contains(&target)
    {
        return;
    }
    let Some(state) = states.get(runtime, lethal.actor, lethal.session) else {
        return;
    };
    attempt.scored.push(target);
    if attempt
        .charges
        .guardian_defeated(state.character_facts().vocation)
    {
        states.owner_wake.notify_one();
    }
}
