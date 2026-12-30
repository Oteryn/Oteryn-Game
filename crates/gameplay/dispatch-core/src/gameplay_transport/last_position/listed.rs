//! Core part of `gameplay_transport::last_position::listed`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::channel_journal::NotRecorded;
use super::Capture;
use super::LastPositions;
use super::Saved;
use super::Track;
use crate::domain::CharacterId;
use crate::durability::channel_batch::PositionValue;
use crate::durability::channel_batch::SaveSession;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::GameSessionId;
use crate::foundation::GameSessionState;
use crate::foundation::RuntimeScopeRefV1;
use crate::gameplay_transport::AdmissionOwners;
use crate::gameplay_transport::channel_journal::ChannelJournal;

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

impl AdmissionOwners<'_, '_, '_> {
    pub fn record_position(
        &self,
        journal: &ChannelJournal,
        listed: SaveSession,
        track: &Track,
        capture: Box<Capture>,
    ) {
        let positions = &self.states.last_positions;
        let session = listed.game_session;
        let saved = Saved::of(&capture.record);
        let now = positions
            .tracked(session)
            .filter(|now| now.actor == track.actor);
        if now.is_some_and(|now| now.holds(saved)) {
            positions.settled(session, track.actor, None, capture.at);
            journal.values_came(session, capture.at.into());
            return;
        }
        let at = capture.at;
        let value = PositionValue {
            write_sequence: capture.write_sequence,
            record: capture.record,
        };
        let since = now.unwrap_or(*track).unsaved_since();
        // A refused one is taken again in the next round, or by the periodic writer.
        match journal.record_position_since(listed, value, since.into(), at.into()) {
            Ok(true) => positions.settled(session, track.actor, Some(saved), at),
            // The list has a newer one, which settled the track itself.
            Ok(false) | Err(NotRecorded::Ended) => {}
            Err(_) => journal.values_left_out(),
        }
    }

    /// The stored lease of each session, if it plays on a Channel now. A failed read is no
    /// answer: the next round asks again, and the periodic writer goes on meanwhile.
    pub async fn leases(
        &self,
        returned: &[(GameSessionId, Track, Box<Capture>)],
    ) -> Vec<Option<SaveSession>> {
        let sessions = returned.iter().map(|(session, ..)| *session).collect();
        let read = FreshAdmissionStore::from_root(self.root.clone())
            .current_sessions_at(sessions)
            .await;
        let Ok(read) = read else { return Vec::new() };
        read.into_iter()
            .zip(returned)
            .map(|(current, (session, ..))| {
                let current = current?;
                let on_channel = matches!(
                    current.current_runtime_scope(),
                    RuntimeScopeRefV1::Channel { .. }
                );
                (on_channel && current.session_state() != GameSessionState::Terminal).then_some(
                    SaveSession {
                        character: CharacterId::from_bytes(
                            *current.commit().character_id().as_bytes(),
                        )
                        .ok()?,
                        game_session: *session,
                        lease_generation: current.current_character_lease().generation(),
                    },
                )
            })
            .collect()
    }
}
