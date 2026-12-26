//! Core part of `gameplay_transport::chat_intent::private_echo`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::chat::EGRESS_MAX_LINES;
use oteryn_protocol_oteryn::chat::line_extended::PrivateEcho;

impl ChatRuntime {
    /// Queues the echo of an accepted private line of `session`. The queue keeps the newest
    /// `EGRESS_MAX_LINES`; an unknown session, an invalid name or text queues nothing.
    pub fn push_private_echo(
        &self,
        session: GameSessionId,
        recipient_name: &str,
        text: &str,
    ) -> bool {
        let (Ok(recipient), Ok(text)) =
            (CharacterName::parse(recipient_name), ChatText::parse(text))
        else {
            return false;
        };
        let Ok(mut sessions) = self.sessions.lock() else {
            return false;
        };
        let Some(entry) = sessions.get_mut(&session) else {
            return false;
        };
        if entry.echoes.len() >= EGRESS_MAX_LINES {
            entry.echoes.pop_front();
        }
        entry.echoes.push_back(PrivateEcho {
            speaker_name: entry.name.clone(),
            recipient_name: recipient.as_str().to_owned(),
            text: text.as_str().to_owned(),
        });
        true
    }

    /// The oldest undelivered echo of `session`.
    pub fn next_private_echo(&self, session: GameSessionId) -> Option<PrivateEcho> {
        self.sessions
            .lock()
            .ok()?
            .get_mut(&session)?
            .echoes
            .pop_front()
    }
}
