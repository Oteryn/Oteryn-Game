//! Canonical HP, condition and movement consumers for admitted Drome effects.
use super::*;
pub(super) fn apply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    states: Option<&mut crate::gameplay_transport::actor_spell::ChannelSpellStates>,
    recipients: Recipients<'_>,
    ordinal: u64,
    now: crate::foundation::owner_timer::SemanticTimeMicros,
    effect: Effect,
) -> bool {
    oteryn_gameplay_dispatch_quests::gameplay_transport::tibiadrome::modifiers::actions::apply(
        &owner.quests(),
        runtime,
        states,
        recipients,
        ordinal,
        now,
        effect,
    )
}
