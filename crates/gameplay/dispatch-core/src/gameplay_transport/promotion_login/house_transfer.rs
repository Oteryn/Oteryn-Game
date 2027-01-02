//! Core part of `gameplay_transport::promotion_login::house_transfer`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::GameSessionId;
use super::PremiumSessions;

impl PremiumSessions {
    /// The caller independently proves the committed same-account handoff.
    /// Register its successor before removing the predecessor, so a late
    /// release cannot cancel this account's live puller or lose promotion data.
    pub fn transfer_session(
        &mut self,
        account: [u8; 16],
        source: GameSessionId,
        destination: GameSessionId,
    ) -> bool {
        if source == destination
            || self.account_of(source).is_some_and(|held| held != account)
            || self
                .account_of(destination)
                .is_some_and(|held| held != account)
            || conflict(&self.1, source, destination)
            || conflict(&self.2, source, destination)
        {
            return false;
        }
        self.admit(account, destination);
        if let Some(value) = self.1.remove(&source) {
            self.1.insert(destination, value);
        }
        if let Some(value) = self.2.remove(&source) {
            self.2.insert(destination, value);
        }
        if let Some(sessions) = self.0.get_mut(&account) {
            sessions.remove(&source);
        }
        true
    }

    /// Only observations: Premium eligibility is still read from its account
    /// owner at use. A failed promotion read leaves an already retained view.
    pub fn restore_promotion_snapshot(
        &mut self,
        account: [u8; 16],
        session: GameSessionId,
        promoted: bool,
        premium: bool,
    ) -> bool {
        if self.account_of(session) != Some(account) {
            return false;
        }
        self.2.insert(session, promoted);
        self.1.insert(
            session,
            oteryn_gameplay_progression::promotion::login_projection(promoted, premium),
        );
        true
    }
}

fn conflict(
    values: &std::collections::HashMap<GameSessionId, bool>,
    source: GameSessionId,
    destination: GameSessionId,
) -> bool {
    matches!((values.get(&source), values.get(&destination)), (Some(before), Some(after)) if before != after)
}
