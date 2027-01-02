//! A source-qualified context owns modifier policy; the legacy hall is never its proof.
use super::*;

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

#[cfg(test)]
pub(in crate::gameplay_transport) fn snapshot(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
) -> Option<oteryn_protocol_oteryn::arena::DromeHazards> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::tibiadrome::modifiers::hazards::snapshot(
        &owner.quests(),
        session,
    )
}
