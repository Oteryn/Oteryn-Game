//! Crystal teleport_step_event.lua:26–227. Only a committed Player STEP can
//! consume this source-created action50001 Item. SQL work remains queued until
//! its immutable receipt is reconciled; cancellation never loses the ingress.
use super::*;
use crate::durability::{
    creature_source_items::RottenPortalCallback, spell_owner_commit::SpellLanePermit,
};
use crate::foundation::MovementPositionSnapshot;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::rotten_blood_callbacks::advanced::step::ready;

pub(in crate::gameplay_transport) async fn step_in(
    owner: &super::super::super::ComposedFreshAdmission<'_, '_, '_>,
    permit: &SpellLanePermit,
    actor: ExactActorRef,
    session: GameSessionId,
    committed: MovementPositionSnapshot,
    now: u64,
) {
    oteryn_gameplay_dispatch_quests::gameplay_transport::rotten_blood_callbacks::advanced::step::step_in(&owner.quests(), permit, actor, session, committed, now).await;
}

pub(in crate::gameplay_transport) fn committed(
    owner: &super::super::super::ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    callback: &Arc<RottenPortalCallback>,
) -> Result<(), ()> {
    let Some(index) = states
        .rotten_blood_callbacks
        .advanced
        .steps
        .iter()
        .position(|s| Arc::ptr_eq(&s.callback, callback))
    else {
        return Ok(());
    };
    let step = &states.rotten_blood_callbacks.advanced.steps[index];
    let source = Arc::clone(&step.callback);
    let centre = step.centre;
    let elders = step.elders.clone();
    if states.rotten_blood_callbacks.advanced.massive.len() + 2 > massive::MAX_PENDING {
        return Err(());
    }
    massive::deadlines(source.due_us())?;
    for elder in &elders {
        if runtime.contains_live_creature(*elder) {
            runtime.remove_encounter_actor(*elder).map_err(|_| ())?;
        }
    }
    // These are source-global flags scoped to this exact registered Instance.
    // Nil boss/target leaves both flags paused, exactly as the early Lua returns.
    massive::set_paused(&mut states.rotten_blood_callbacks.advanced, centre, true);
    massive::schedule(owner, runtime, states, source, centre)?;
    states.rotten_blood_callbacks.advanced.steps.remove(index);
    Ok(())
}
