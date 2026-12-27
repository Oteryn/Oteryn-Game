//! The positions and conditions that wait in the list of the Channel (`channel_journal`) beside the items, so
//! that both go back to the same moment after a crash. What the list cannot carry stays with the
//! periodic writer: the residents of a House, and a refill that belongs to a vocation.
use super::{Capture, Captured, LAST_POSITION_WRITE_BATCH, LastPositions, Saved, Track};
use crate::domain::CharacterId;
use crate::durability::channel_batch::{PositionValue, SaveSession};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{GameSessionId, GameSessionState, RuntimeScopeRefV1};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::channel_journal::{ChannelJournal, NotRecorded};
use crate::gameplay_transport::condition_persistence::is_bare;
use std::time::Instant;

impl LastPositions {
    /// The lease under which `session` plays on this Channel, for the list.
    pub(super) fn played_as(&self, session: GameSessionId, fence: &CurrentCharacterGameplayFence) {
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
    pub(in crate::gameplay_transport) fn listed(
        &self,
        session: GameSessionId,
    ) -> Option<SaveSession> {
        self.tracked(session)?.listed
    }

    fn listed_as(&self, listed: SaveSession) {
        if let Ok(mut tracks) = self.tracks.lock()
            && let Some(track) = tracks.get_mut(&listed.game_session)
        {
            track.listed = Some(listed);
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Put the present position, HP, mana and conditions of every living player into the list.
    /// The place is left out when it is the last one that was written or put there. The lease of
    /// a session that came back from a House is not known in memory. It is read once, after all
    /// others are recorded.
    pub(in crate::gameplay_transport) async fn record_positions(&self, journal: &ChannelJournal) {
        let positions = &self.states.last_positions;
        let mut returned = Vec::new();
        for (session, track) in positions.due(Instant::now(), true) {
            let listed = track.listed.or_else(|| journal.session_of(session));
            let capture = match self.capture_last_position(&track, session).await {
                Captured::At(capture) => capture,
                Captured::Held(_) | Captured::Vocation(_) => {
                    journal.values_left_out();
                    continue;
                }
                Captured::Dead | Captured::Gone => continue,
            };
            // The periodic writer writes these two.
            if capture.house.is_some() || capture.pending_vocation_refill.is_some() {
                if capture.pending_vocation_refill.is_some()
                    || track.written != Some(Saved::of(&capture.record))
                {
                    journal.values_left_out();
                }
                continue;
            }
            if let Some(listed) = listed {
                self.record_position(journal, listed, &track, capture);
                self.record_conditions(journal, listed, &track).await;
            } else {
                returned.push((session, track, capture));
            }
        }
        for batch in returned.chunks(LAST_POSITION_WRITE_BATCH) {
            let mut leases = self.leases(batch).await.into_iter();
            for (_, track, capture) in batch {
                let Some(listed) = leases.next().flatten() else {
                    journal.values_left_out();
                    continue;
                };
                positions.listed_as(listed);
                self.record_position(journal, listed, track, capture.clone());
                self.record_conditions(journal, listed, track).await;
            }
        }
    }

    /// The conditions and cooldowns beside the place. One that has none is written once.
    async fn record_conditions(
        &self,
        journal: &ChannelJournal,
        listed: SaveSession,
        track: &Track,
    ) {
        let Some(value) = self.present_conditions(track.actor, listed).await else {
            return;
        };
        let bare = is_bare(&value.snapshot);
        let positions = &self.states.last_positions;
        let known = positions
            .tracked(listed.game_session)
            .is_some_and(|now| now.actor == track.actor && now.bare);
        if bare && known {
            return;
        }
        if let Err(refused) = journal.record_conditions(listed, value) {
            if refused != NotRecorded::Ended {
                journal.values_left_out();
            }
            return;
        }
        if let Ok(mut tracks) = positions.tracks.lock()
            && let Some(now) = tracks.get_mut(&listed.game_session)
            && now.actor == track.actor
        {
            now.bare = bare;
        }
    }

    fn record_position(
        &self,
        journal: &ChannelJournal,
        listed: SaveSession,
        track: &Track,
        capture: Box<Capture>,
    ) {
        let positions = &self.states.last_positions;
        let session = listed.game_session;
        let saved = Saved::of(&capture.record);
        let known = positions
            .tracked(session)
            .is_some_and(|now| now.actor == track.actor && now.written == Some(saved));
        if known {
            positions.settled(session, track.actor, None, capture.at);
            return;
        }
        let at = capture.at;
        let value = PositionValue {
            write_sequence: capture.write_sequence,
            record: capture.record,
        };
        // A refused one is taken again in the next round, or by the periodic writer.
        match journal.record_position(listed, value) {
            Ok(()) => positions.settled(session, track.actor, Some(saved), at),
            Err(NotRecorded::Ended) => {}
            Err(_) => journal.values_left_out(),
        }
    }

    /// The stored lease of each session, if it plays on a Channel now. A failed read is no
    /// answer: the next round asks again, and the periodic writer goes on meanwhile.
    async fn leases(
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
