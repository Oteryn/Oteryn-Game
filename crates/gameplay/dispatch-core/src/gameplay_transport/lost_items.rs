//! Core part of `gameplay_transport::lost_items`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::gameplay_transport::AdmissionOwners;
use crate::gameplay_transport::encounter_phases::LostItem;

impl AdmissionOwners<'_, '_, '_> {
    pub fn take_lost_items(&self) -> Vec<LostItem> {
        // A busy owner is asked at the next look.
        self.states.spell_states.try_lock().map_or_else(
            |_| Vec::new(),
            |states| states.encounter_phases.take_lost_items(),
        )
    }
}
