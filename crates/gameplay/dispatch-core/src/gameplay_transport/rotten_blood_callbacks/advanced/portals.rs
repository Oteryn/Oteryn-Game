//! Core part of `gameplay_transport::rotten_blood_callbacks::advanced::portals`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

#[derive(Debug, Clone)]
pub struct Pending {
    pub original_due: u64,
    pub callback: Arc<crate::durability::creature_source_items::RottenPortalCallback>,
}

impl Pending {
    pub fn from_callback(
        callback: Arc<crate::durability::creature_source_items::RottenPortalCallback>,
    ) -> Self {
        Self {
            original_due: callback.due_us(),
            callback,
        }
    }
}
