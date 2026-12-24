//! The positions that wait in the list of the Channel (`channel_journal`) beside the items, so
//! that both go back to the same moment after a crash. What the list cannot carry stays with the
//! periodic writer: the residents of a House, and a refill that belongs to a vocation.
use super::{Captured, LastPositions, Saved};
use crate::durability::channel_batch::{PositionValue, SaveSession};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::foundation::{GameSessionId, RuntimeScopeRefV1};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::channel_journal::ChannelJournal;
use std::time::Instant;

impl LastPositions {
    /// The lease under which `session` plays on this Channel, for the list.
    pub(super) fn played_as(&self, session: GameSessionId, fence: &CurrentCharacterGameplayFence) {
        if matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
            && fence.game_session_id == session
            && let Ok(mut tracks) = self.tracks.lock()
            && let Some(track) = tracks.get_mut(&session)
        {
            track.listed = Some(SaveSession {
                character: fence.character_id,
                game_session: session,
                lease_generation: fence.character_lease_generation,
            });
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Put the present position, HP and mana of every living player into the list, unless it is
    /// the last one that was written or put there. A session that came back from a House enters
    /// here with its first item action, because only then its new lease is known in memory.
    pub(in crate::gameplay_transport) async fn record_positions(&self, journal: &ChannelJournal) {
        let positions = &self.states.last_positions;
        for (session, track) in positions.due(Instant::now(), true) {
            let Some(listed) = track.listed.or_else(|| journal.session_of(session)) else {
                continue;
            };
            let Captured::At(capture) = self.capture_last_position(&track, session).await else {
                continue;
            };
            if capture.house.is_some() || capture.pending_vocation_refill.is_some() {
                continue;
            }
            let saved = Saved::of(&capture.record);
            let known = positions
                .tracked(session)
                .is_some_and(|now| now.actor == track.actor && now.written == Some(saved));
            if known {
                positions.settled(session, track.actor, None, capture.at);
                continue;
            }
            let value = PositionValue {
                write_sequence: capture.write_sequence,
                record: capture.record,
            };
            // A refused one is taken again in the next round, or by the periodic writer.
            if journal.record_position(listed, value).is_ok() {
                positions.settled(session, track.actor, Some(saved), capture.at);
            }
        }
    }
}
