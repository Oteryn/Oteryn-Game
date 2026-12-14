use super::TestResult;
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use oteryn_protocol_oteryn::inventory_capacity::{
    CAPABILITY_INVENTORY_CAPACITY_V1, InventoryCapacity,
};
use oteryn_protocol_oteryn::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY;
use oteryn_protocol_oteryn::world_spatial_entities::{
    DeltaSidecar, EntityFields, decode_world_spatial_entities_delta_with_sidecar,
};
use oteryn_protocol_oteryn::{MessageType, WireEnvelopeView, decode_state_delta};

pub(super) fn select(command_capability: u32) -> TestResult<SelectedCapabilities> {
    // These fixture worlds do not negotiate the production bundle's offer.
    let ids = [4, 6, CAPABILITY_INVENTORY_CAPACITY_V1, command_capability];
    let offered = ids.map(|id| OfferedCapability { id, requires: &[] });
    SelectedCapabilities::select(&offered, &ids).ok_or("capacity capabilities".into())
}

pub(super) fn capacity(
    envelope: WireEnvelopeView<'_>,
    selected: SelectedCapabilities,
) -> TestResult<Option<InventoryCapacity>> {
    if envelope.message_type() != MessageType::StateDelta {
        return Ok(None);
    }
    let delta = decode_state_delta(envelope.payload())?;
    if delta.domain_id != STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY || delta.delta_type != 2 {
        return Ok(None);
    }
    let fields = EntityFields::selected(selected.as_slice());
    let (_, _, sidecar) = decode_world_spatial_entities_delta_with_sidecar(delta.payload, fields)
        .map_err(super::fixture::debug)?;
    Ok(match sidecar {
        Some(DeltaSidecar::InventoryCapacity(capacity)) => Some(capacity),
        _ => None,
    })
}
