//! Core part of `gameplay_transport::last_position::listed`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::LastPositions;
use crate::durability::channel_batch::SaveSession;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::foundation::GameSessionId;
use crate::foundation::RuntimeScopeRefV1;

impl LastPositions {
    /// The lease under which `session` plays on this Channel, for the list.
    pub fn played_as(&self, session: GameSessionId, fence: &CurrentCharacterGameplayFence) {
        if matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
            && fence.game_session_id == session
        {
            self.listed_as(SaveSession {
                character: fence.character_id,
                game_session: session,
                lease_generation: fence.character_lease_generation,
            });
        }
    }

    /// The lease under which `session` plays in the list, if it is known.
    pub fn listed(&self, session: GameSessionId) -> Option<SaveSession> {
        self.tracked(session)?.listed
    }

    pub fn listed_as(&self, listed: SaveSession) {
        if let Ok(mut tracks) = self.tracks.lock()
            && let Some(track) = tracks.get_mut(&listed.game_session)
        {
            track.listed = Some(listed);
        }
    }
}
