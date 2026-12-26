//! Registers the listing of a team leader of `oteryn-gameplay-dispatch-social`.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;

use oteryn_gameplay_dispatch_social::gameplay_transport::team_finder_leader;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_social::gameplay_transport::team_finder_leader::STALL_TEAM_FINDER_COMMIT;
pub(super) use oteryn_gameplay_dispatch_social::gameplay_transport::team_finder_leader::TeamFinderNotice;
use oteryn_protocol_oteryn::team_finder::LeaderListing;

macro_rules! authority_methods {
    () => {
        fn team_finder_is_premium(
            &self,
            _session: $crate::foundation::GameSessionId,
        ) -> impl std::future::Future<Output = bool> {
            async { false }
        }

        fn team_finder_leader(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _command: u64,
            _listing: Option<oteryn_protocol_oteryn::team_finder::LeaderListing>,
        ) -> impl std::future::Future<Output = Option<bool>> {
            async { Some(false) }
        }
        fn retire_lapsed_team_finder_listing(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _already_retired: bool,
        ) -> impl std::future::Future<Output = bool> {
            async { false }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn team_finder_is_premium(&self, session: $crate::foundation::GameSessionId) -> bool {
            self.session_premium_gate(session).await.premium_current()
        }

        async fn team_finder_leader(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            command: u64,
            listing: Option<oteryn_protocol_oteryn::team_finder::LeaderListing>,
        ) -> Option<bool> {
            team_finder_leader::execute(self, admitted, command, listing).await
        }
        async fn retire_lapsed_team_finder_listing(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            already_retired: bool,
        ) -> bool {
            team_finder_leader::retire_lapsed(self, admitted, already_retired).await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    listing: Option<LeaderListing>,
) -> Option<bool> {
    team_finder_leader::execute(&owner.social(), admitted, command_id, listing).await
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn team_finder_premium_accounts(&self) -> Vec<Vec<u8>> {
        let Some(premium) = self.premium_coordinator else {
            return Vec::new();
        };
        self.states
            .premium_sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .accounts()
            .filter(|&account| premium.current_premium(account))
            .map(|account| account.to_vec())
            .collect()
    }
}

pub(super) async fn retire_lapsed(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    already_retired: bool,
) -> bool {
    team_finder_leader::retire_lapsed(&owner.social(), admitted, already_retired).await
}
