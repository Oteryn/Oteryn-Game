//! Shared conditions belong to the retained Phosphorus visit.

use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::phosphorus::TRIAL;

pub fn clear(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
) {
    let Some(state) = states.get(runtime, actor, session) else {
        return;
    };
    let expected = state.owned_conditions();
    let mut conditions = expected.clone();
    let cleared_curse = conditions.remove_definition(TRIAL.curse);
    let cleared_root = conditions.remove_definition(TRIAL.root);
    if cleared_curse || cleared_root {
        let mut next = state.clone();
        if next.apply_batch_conditions(expected, &conditions).is_ok()
            && next.advance_batch_revision().is_ok()
            && states.commit(runtime, actor, session, next)
        {
            states.owner_wake.notify_one();
        }
    }
}
