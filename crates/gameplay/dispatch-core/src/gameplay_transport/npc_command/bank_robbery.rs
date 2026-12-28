//! Core part of `gameplay_transport::npc_command::bank_robbery`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

#[cfg(any(test, feature = "test-support"))]
use super::*;

#[cfg(any(test, feature = "test-support"))]
impl NpcConversations {
    pub fn fixture_lose_robbery_ack(
        &self,
        session: GameSessionId,
        command: u64,
    ) -> Result<(), &'static str> {
        let mut sessions = self.sessions.lock().map_err(|_| "sessions")?;
        sessions
            .get_mut(&session)
            .ok_or("session")?
            .interrupt_robbery_after_commit = Some(command);
        Ok(())
    }
}
