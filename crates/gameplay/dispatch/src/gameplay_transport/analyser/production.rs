//! The owner-facing producer and connection reads. All live reads use their runtime guard.
use super::*;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn analyser_snapshot(
        &self,
        admitted: AdmittedSession,
    ) -> Option<bool> {
        self.owners.analyser_snapshot(admitted).await
    }

    pub(in crate::gameplay_transport) async fn analyser_next(
        &self,
        admitted: AdmittedSession,
    ) -> Option<Vec<u8>> {
        self.owners.analyser_next(admitted).await
    }
}
