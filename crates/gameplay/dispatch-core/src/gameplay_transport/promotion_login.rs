//! Core part of `gameplay_transport::promotion_login`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod house_transfer;

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromotionSnapshot {
    Unknown,
    Known(bool),
}

/// PREM-1b (D476): the sessions of this node holding each account's Premium registration.
#[derive(Default)]
pub struct PremiumSessions(
    std::collections::HashMap<[u8; 16], std::collections::HashSet<GameSessionId>>,
    pub std::collections::HashMap<GameSessionId, bool>,
    /// VITALS-SOUL-1: the stored promotion read at admission, for the soul cadence only.
    pub std::collections::HashMap<GameSessionId, bool>,
);

impl PremiumSessions {
    pub fn admit(&mut self, account_id: [u8; 16], session: GameSessionId) {
        self.0.entry(account_id).or_default().insert(session);
    }

    /// Drops `session`'s registration. True only when it held one and was the account's last,
    /// so a repeated release, or one racing a successor's admission, stops no pulls.
    /// PREM-WIRE-1: the account `session` was admitted for, if it holds a registration.
    pub fn account_of(&self, session: GameSessionId) -> Option<[u8; 16]> {
        self.0
            .iter()
            .find_map(|(account, sessions)| sessions.contains(&session).then_some(*account))
    }

    pub fn accounts(&self) -> impl Iterator<Item = [u8; 16]> + '_ {
        self.0.keys().copied()
    }

    pub fn promotion_snapshot(&self, session: GameSessionId) -> PromotionSnapshot {
        self.2
            .get(&session)
            .copied()
            .map_or(PromotionSnapshot::Unknown, PromotionSnapshot::Known)
    }

    pub fn release(&mut self, account_id: [u8; 16], session: GameSessionId) -> bool {
        self.1.remove(&session);
        self.2.remove(&session);
        let Some(sessions) = self.0.get_mut(&account_id) else {
            return false;
        };
        if !sessions.remove(&session) || !sessions.is_empty() {
            return false;
        }
        self.0.remove(&account_id);
        true
    }
}

impl PremiumSessions {
    pub fn transfer_activity(
        &mut self,
        destination: &mut Self,
        old: GameSessionId,
        new: GameSessionId,
    ) {
        if let Some(account) = self.account_of(old) {
            destination.admit(account, new);
            if let Some(value) = self.1.remove(&old) {
                destination.1.insert(new, value);
            }
            if let Some(value) = self.2.remove(&old) {
                destination.2.insert(new, value);
            }
            // The shared Premium refresher keeps its live account registration.
            if let Some(sessions) = self.0.get_mut(&account) {
                sessions.remove(&old);
            }
            if self
                .0
                .get(&account)
                .is_some_and(|sessions| sessions.is_empty())
            {
                self.0.remove(&account);
            }
        }
    }
}
