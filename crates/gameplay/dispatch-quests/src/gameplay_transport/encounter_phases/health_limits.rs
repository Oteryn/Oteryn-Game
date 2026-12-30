//! Resolve temporary encounter caps in the same owner turn as other wave effects.
use super::{ChannelRuntimeV1, ChannelSpellStates, Fight};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};

pub(super) fn draw(runtime: &ChannelRuntimeV1, key: u64, now: u64) -> impl FnOnce() -> u8 + use<> {
    let mut occurrence = [0; 16];
    occurrence[..8].copy_from_slice(&key.to_be_bytes());
    occurrence[8..].copy_from_slice(&now.to_be_bytes());
    let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
    move || {
        deterministic_decision_u64(
            &root,
            DecisionOccurrenceId::from_bytes(occurrence),
            "encounter.beam",
            0,
        )
        .map_or(100, |v| (v % 100) as u8)
    }
}

pub(super) fn sync(runtime: &ChannelRuntimeV1, states: &mut ChannelSpellStates) {
    let Ok(active) = states.encounter_phases.active.lock() else {
        return;
    };
    let mut caps = Vec::new();
    for phase in active.iter() {
        if let Fight::KingZelos(fight) = &phase.fight {
            caps.extend(fight.health_limits());
        }
    }
    drop(active);
    let changes = states
        .actors
        .iter()
        .filter_map(|(actor, session, state)| {
            let cap = caps
                .iter()
                .find(|(a, s, _)| a == actor && s == session)
                .map(|t| t.2);
            (state.encounter_health_percent() != cap).then_some((*actor, *session, cap))
        })
        .collect::<Vec<_>>();
    for (actor, session, cap) in changes {
        if !states.has_pending_spell_commit(actor, session)
            && let Some(state) = states.get_mut(runtime, actor, session)
        {
            state.set_encounter_health_percent(cap);
        }
    }
}

pub(crate) fn cleanse(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: super::ExactActorRef,
    session: super::GameSessionId,
    now_ms: u64,
) {
    if states.has_pending_spell_commit(actor, session)
        || runtime.assert_actor_spell_unreserved(actor).is_err()
    {
        return;
    }
    let Ok(mut active) = states.encounter_phases.active.lock() else {
        return;
    };
    for phase in active.iter_mut() {
        if let Fight::KingZelos(fight) = &mut phase.fight
            && fight.cleanse(runtime, actor, session, now_ms, |r, p| {
                super::placement(&phase.cells, r, p)
            })
        {
            drop(active);
            sync(runtime, states);
            return;
        }
    }
}
