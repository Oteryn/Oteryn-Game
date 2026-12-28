//! C08: project the admitted actor's live conditions and timed equipment.

use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::OfferedCapability;
use oteryn_protocol_oteryn::condition_status::CAPABILITY_CONDITION_STATUS_V1;

pub fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    base.iter()
        .copied()
        .filter(|entry| available || entry.id != CAPABILITY_CONDITION_STATUS_V1)
        .collect()
}
