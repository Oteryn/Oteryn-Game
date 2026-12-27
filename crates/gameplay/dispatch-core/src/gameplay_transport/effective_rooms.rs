//! Core part of `gameplay_transport::effective_rooms`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::gameplay_transport::AdmissionOwners;
impl super::AdmissionOwners<'_, '_, '_> {
    pub fn effective_rooms(&self) -> &super::SeamRooms<'_> {
        self.rooms()
    }
}

impl super::AdmissionOwners<'_, '_, '_> {
    pub fn effective_movement_cells(&self) -> &crate::content::NativeEntryMovementCells {
        self.movement_cells()
    }
}
