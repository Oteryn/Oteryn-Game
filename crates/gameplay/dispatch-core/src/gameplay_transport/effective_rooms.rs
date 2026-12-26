//! Core part of `gameplay_transport::effective_rooms`, moved unchanged from `oteryn-gameplay-dispatch`.

impl super::AdmissionOwners<'_, '_, '_> {
    pub fn effective_rooms(&self) -> &super::SeamRooms<'_> {
        self.rooms()
    }
}
