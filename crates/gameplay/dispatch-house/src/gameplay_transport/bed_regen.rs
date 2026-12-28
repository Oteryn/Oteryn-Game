//! Admission projection of BED-REGEN durable Soul/food and online residuals.

use crate::foundation::WorldId;
use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::AdmissionPosition;

pub fn admitted_rest(decided: &AdmissionPosition, world: WorldId) -> Option<[u32; 4]> {
    match decided {
        AdmissionPosition::Stored(row) if row.record.world_id == world => row.record.rest,
        AdmissionPosition::Arrival(_, _, rest) | AdmissionPosition::Relocated(_, _, rest) => *rest,
        _ => None,
    }
}
