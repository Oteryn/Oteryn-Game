//! Crystal teleport_step_event.lua:26–227. Only a committed Player STEP can
//! consume this source-created action50001 Item. SQL work remains queued until
//! its immutable receipt is reconciled; cancellation never loses the ingress.

use crate::durability::creature_source_items::RottenPortalCallback;
use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::advanced::step::PendingStep;
use std::sync::Arc;

pub fn ready(steps: &[PendingStep], now: u64) -> Option<Arc<RottenPortalCallback>> {
    steps
        .iter()
        .find(|step| step.callback.due_us() <= now)
        .map(|step| Arc::clone(&step.callback))
}
