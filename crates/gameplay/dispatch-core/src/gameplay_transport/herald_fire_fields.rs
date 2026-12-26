//! Core part of `gameplay_transport::herald_fire_fields`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::creature_source_items::HeraldFieldClear;
use crate::durability::creature_source_items::HeraldFieldRefresh;
use std::sync::Arc;

#[derive(Debug, Default)]
pub struct HeraldFieldSchedule {
    pub next_cast_us: Option<u64>,
    pub pending: Option<Arc<HeraldFieldRefresh>>,
    pub floor_reset: Option<Arc<HeraldFloorReset>>,
}

impl HeraldFieldSchedule {
    pub fn next_due(&self) -> Option<u64> {
        self.pending
            .as_ref()
            .map(|refresh| refresh.due_us())
            .or(self.next_cast_us)
    }
}

pub type Plate = (u64, crate::map::view::EntryFacts);

#[derive(Debug)]
pub struct HeraldFloorReset {
    pub clear: HeraldFieldClear,
    pub plates: [Plate; 3],
}
