//! A source-qualified context owns modifier policy; the legacy hall is never its proof.
use super::*;
use oteryn_gameplay_dispatch_quests::gameplay_transport::tibiadrome::entry_room;
mod actions;
mod hazards;
#[cfg(test)]
mod test_context;
pub(in crate::gameplay_transport) use hazards::snapshot;
use oteryn_gameplay_entities::runtime_actor_carrier::tibiadrome_modifiers::{
    DromeCreatureRole, DromeModifier, DromeModifierEffect as Effect, DromeModifierState,
    drome_rotation_modifiers,
};
#[cfg(test)]
pub(super) use test_context::mechanics_test_opponent;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::tibiadrome::modifiers::ModifierOwner;
use oteryn_gameplay_dispatch_quests::gameplay_transport::tibiadrome::modifiers::Recipients;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::tibiadrome::modifiers::deaths;

/// Build a run from the durable rotation and the current Channel's admitted map and pool.
pub(super) fn qualified_context(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    run: [u8; 16],
    rotation: u32,
    center: MovementLocalPosition,
) -> Option<ModifierOwner> {
    let room = entry_room(&owner.quests(), runtime, center)?;
    #[cfg(test)]
    if let Some(context) = test_context::context(owner, runtime, run, 1, center) {
        return Some(context);
    }

    for role in DromeCreatureRole::ALL {
        let policy = runtime.companion_policy(role.key()).ok()?;
        // The generic lookup also accepts display names. Drome requires exact native keys.
        if policy.definition_key != role.key() {
            return None;
        }
    }

    let state = DromeModifierState::new(
        drome_rotation_modifiers(rotation),
        run,
        1,
        room,
        owner.owner_now().get(),
    )
    .ok()?;
    Some(ModifierOwner {
        state,
        pending: Vec::new(),
        ordinal: 0,
        melee_ordinal: 0,
        admission_size: None,
        hazards: Vec::new(),
    })
}

pub(super) fn tick(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    battle: &mut Battle,
    players: &[(ExactActorRef, GameSessionId)],
) {
    oteryn_gameplay_dispatch_quests::gameplay_transport::tibiadrome::modifiers::tick(
        &owner.quests(),
        runtime,
        battle,
        players,
    );
}

pub(in crate::gameplay_transport) fn melee(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    source: ExactActorRef,
) {
    oteryn_gameplay_dispatch_quests::gameplay_transport::tibiadrome::modifiers::melee(
        &owner.quests(),
        runtime,
        source,
    );
}
