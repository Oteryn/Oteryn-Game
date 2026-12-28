//! C14 authoritative trained progress projection.

use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::OfferedCapability;
use oteryn_protocol_oteryn::skill_progress::CAPABILITY_SKILL_PROGRESS_V1;

/// Preserve bundle membership and withhold the read when the training formula is absent.
pub fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    base.iter()
        .copied()
        .filter(|entry| available || entry.id != CAPABILITY_SKILL_PROGRESS_V1)
        .collect()
}
