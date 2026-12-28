//! Core part of `gameplay_transport::npc_command::session_transfer`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::GameSessionId;
use super::NpcConversations;
use super::SessionNpc;

impl NpcConversations {
    pub fn house_transfer_ready(&self, source: GameSessionId, destination: GameSessionId) -> bool {
        source != destination
            && self.sessions.lock().is_ok_and(|sessions| {
                !sessions.contains_key(&source) || !sessions.contains_key(&destination)
            })
    }

    /// The caller owns an actual committed edge. Preserve only monotone talk
    /// history; never retarget a Bank confirmation, native receipt or NPC handle.
    pub fn transfer_house_session(
        &self,
        source: GameSessionId,
        destination: GameSessionId,
    ) -> bool {
        if source == destination {
            return false;
        }
        let Ok(mut sessions) = self.sessions.lock() else {
            return false;
        };
        if sessions.contains_key(&source) && sessions.contains_key(&destination) {
            return false;
        }
        if let Some(old) = sessions.remove(&source) {
            sessions.insert(
                destination,
                SessionNpc {
                    recent: old.recent,
                    ..SessionNpc::default()
                },
            );
        }
        true
    }
}
