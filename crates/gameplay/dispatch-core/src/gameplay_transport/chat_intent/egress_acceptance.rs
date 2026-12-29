//! Core part of `gameplay_transport::chat_intent::egress_acceptance`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::host::AdmittedSession;
use super::*;

impl ChatRuntime {
    pub fn peek_line(&self, session: GameSessionId) -> Option<ChatLine> {
        self.sessions
            .lock()
            .ok()?
            .get(&session)?
            .egress
            .peek()
            .cloned()
    }
    /// The custody of the line that was taken last was not proven to its end, so it was not sent
    /// and stays the first of its queue.
    pub fn put_back_line(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
        {
            entry.egress.put_back();
        }
    }
    pub fn party_destination(
        &self,
        session: GameSessionId,
    ) -> Option<crate::chat::egress::PartyChatDestination> {
        self.sessions
            .lock()
            .ok()?
            .get(&session)?
            .egress
            .party_destination()
    }
    pub fn accept_party_line(
        &self,
        admitted: &AdmittedSession,
        candidate: &ChatLine,
        destination: crate::chat::egress::PartyChatDestination,
        member: bool,
    ) -> Option<ChatLine> {
        let mut sessions = self.sessions.lock().ok()?;
        let entry = sessions.get_mut(&admitted.game_session_id)?;
        if entry.egress.peek() != Some(candidate)
            || entry.egress.party_destination() != Some(destination)
        {
            return None;
        }
        let line = entry.egress.next_for_write()?;
        if member {
            Some(line)
        } else {
            entry.egress.delivered();
            None
        }
    }
    pub fn guild_sent_at_micros(
        &self,
        session: GameSessionId,
        candidate: &ChatLine,
    ) -> Option<u64> {
        let sessions = self.sessions.lock().ok()?;
        let entry = sessions.get(&session)?;
        if entry.egress.peek() != Some(candidate) {
            return None;
        }
        entry.egress.guild_sent_at_micros()
    }

    pub fn accept_guild_line(
        &self,
        admitted: &AdmittedSession,
        candidate: &ChatLine,
        sent_at_micros: Option<u64>,
        member: bool,
    ) -> Option<ChatLine> {
        let mut sessions = self.sessions.lock().ok()?;
        if !self.guild.matches(admitted) {
            return None;
        }
        let entry = sessions.get_mut(&admitted.game_session_id)?;
        if entry.egress.peek() != Some(candidate)
            || entry.egress.guild_sent_at_micros() != sent_at_micros
        {
            return None;
        }
        let line = entry.egress.next_for_write()?;
        if member {
            Some(line)
        } else {
            entry.egress.delivered();
            None
        }
    }
    pub fn discard_guild_line(
        &self,
        admitted: &AdmittedSession,
        candidate: &ChatLine,
        sent_at_micros: Option<u64>,
    ) {
        self.accept_guild_line(admitted, candidate, sent_at_micros, false);
    }
}
