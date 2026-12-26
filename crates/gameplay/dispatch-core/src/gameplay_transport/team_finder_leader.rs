//! Core part of `gameplay_transport::team_finder_leader`, moved unchanged from `oteryn-gameplay-dispatch-social`.

use crate::durability::team_finder;
use crate::gameplay_transport::AdmissionOwners;

/// Computed in the original transaction, before a COMMIT reply can be lost.
#[derive(Clone)]
pub struct TeamFinderNotice {
    pub actor_text: &'static str,
    pub peer_text: &'static str,
    pub peers: Vec<team_finder::Target>,
    pub legacy: Option<(crate::foundation::GameSessionId, &'static str)>,
}

impl AdmissionOwners<'_, '_, '_> {
    pub fn team_finder_premium_accounts(&self) -> Vec<Vec<u8>> {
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
