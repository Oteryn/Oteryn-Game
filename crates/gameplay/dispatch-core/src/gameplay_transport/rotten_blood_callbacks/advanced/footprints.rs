//! Core part of `gameplay_transport::rotten_blood_callbacks::advanced::footprints`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::creature_source_items::RottenFootprintCallback;
use oteryn_gameplay_entities::carrier::native_translation_events::CommittedRottenTranslation;

#[derive(Debug)]
pub struct Pending {
    pub callback: Arc<RottenFootprintCallback>,
    pub movement: Option<CommittedRottenTranslation>,
}

impl Pending {
    pub(super) fn blocking(&self) -> bool {
        self.movement.is_some() || self.callback.execution_started()
    }
    pub fn due_us(&self) -> u64 {
        self.callback.due_us()
    }
}

impl super::super::RottenBloodCallbacks {
    pub fn movement_callbacks_pending(&self, runtime: &ChannelRuntimeV1) -> bool {
        runtime.rotten_movement_pending() || self.advanced.footprints.iter().any(Pending::blocking)
    }
}
