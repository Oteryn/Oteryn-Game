//! Resolve each canonical main area's durable selection before the native spawn loop.
use super::*;
use crate::gameplay_transport::AdmissionRetryBudget;
use crate::gameplay_transport::connection::AdmissionRefusal;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_progression::gameplay_transport::cyclopedia::respawn::{RespawnInitRefusal};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn initialize_cyclopedia_respawn(
        &self,
    ) -> Result<(), RespawnInitRefusal> {
        self.progression().initialize_cyclopedia_respawn().await
    }

    pub(in crate::gameplay_transport) async fn admit_cyclopedia_respawn(
        &self,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<(), AdmissionRefusal> {
        self.progression().admit_cyclopedia_respawn(budget).await
    }
}
