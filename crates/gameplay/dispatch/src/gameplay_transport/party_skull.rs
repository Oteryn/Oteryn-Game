//! Registers the party icons of `oteryn-gameplay-dispatch-social`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use crate::durability::DurabilityError;
use oteryn_protocol_oteryn::party_skull::{PartyIcon, PvpStatus};

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::party_skull::PartyIconUpdates;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(super) async fn observe_party_skull(
        &self,
        admitted: AdmittedSession,
    ) -> Result<Vec<PartyIcon>, DurabilityError> {
        self.social().observe_party_skull(admitted).await
    }

    pub(super) async fn query_party_skull(
        &self,
        admitted: AdmittedSession,
    ) -> Result<Vec<PartyIcon>, DurabilityError> {
        self.social().query_party_skull(admitted).await
    }

    pub(super) async fn observe_party_skull_for_push(
        &self,
        admitted: AdmittedSession,
    ) -> Result<Vec<PartyIcon>, DurabilityError> {
        self.social().observe_party_skull_for_push(admitted).await
    }

    pub(super) async fn observe_own_pvp(
        &self,
        admitted: AdmittedSession,
    ) -> Result<PvpStatus, DurabilityError> {
        self.social().observe_own_pvp(admitted).await
    }
}
