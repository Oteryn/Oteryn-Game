//! Current bounded native tile projection; immutable command receipt persistence owns bytes.
use super::*;

pub(super) fn publish_hazard(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    modifiers: &mut ModifierOwner,
    kind: DromeModifier,
    positions: &[MovementLocalPosition],
    deadline: u64,
) -> bool {
    oteryn_gameplay_dispatch_quests::gameplay_transport::tibiadrome::modifiers::hazards::publish_hazard(&owner.quests(), runtime, modifiers, kind, positions, deadline)
}
pub(in crate::gameplay_transport) fn snapshot(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
) -> Option<wire::DromeHazards> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::tibiadrome::modifiers::hazards::snapshot(
        &owner.quests(),
        session,
    )
}
