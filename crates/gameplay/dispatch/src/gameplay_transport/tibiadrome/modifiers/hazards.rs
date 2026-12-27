//! Current bounded native tile projection; immutable command receipt persistence owns bytes.
use super::*;

pub(in crate::gameplay_transport) fn snapshot(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
) -> Option<wire::DromeHazards> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::tibiadrome::modifiers::hazards::snapshot(
        &owner.quests(),
        session,
    )
}
