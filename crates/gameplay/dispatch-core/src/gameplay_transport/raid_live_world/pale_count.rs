//! Core part of `gameplay_transport::raid_live_world::pale_count`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::raid_runner::RaidStepIdentity;
use oteryn_gameplay_encounter_rules::raid::PALE_COUNT_EXIT_DELAY_MS;
use oteryn_gameplay_encounter_rules::raid::PALE_COUNT_OPEN_DELAY_MS;
use oteryn_gameplay_encounter_rules::raid::PaleCountLair;

#[derive(Clone, Copy, Debug)]
pub struct PaleCountAccess {
    pub lair: PaleCountLair,
    pub identity: RaidStepIdentity,
    pub deadline: Option<i64>,
}

impl PaleCountAccess {
    pub fn open(self, now: i64) -> bool {
        self.deadline.is_some_and(|close| {
            let open = close - PALE_COUNT_EXIT_DELAY_MS + PALE_COUNT_OPEN_DELAY_MS;
            (open..close).contains(&now)
        })
    }
}
