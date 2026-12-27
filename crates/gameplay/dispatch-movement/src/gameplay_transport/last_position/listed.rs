//! The positions and conditions that wait in the list of the Channel (`channel_journal`) beside the items, so
//! that both go back to the same moment after a crash. What the list cannot carry stays with the
//! periodic writer: the residents of a House, and a refill that belongs to a vocation.
use super::Captured;
use crate::durability::channel_batch::SaveSession;
use crate::durability::character_condition_snapshot::CharacterConditionSnapshot;
use crate::durability::character_last_position::LAST_POSITION_WRITE_BATCH;
use crate::gameplay_transport::host::{MovementHost, MovementOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::{
    ChannelJournal, NotRecorded,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::{Saved, Track};
use std::time::Instant;

/// Nothing runs: the next login finds the same as without a snapshot.
pub fn is_bare(saved: &CharacterConditionSnapshot) -> bool {
    saved.pve_logout_deadline.is_none()
        && saved.spell_cooldowns.is_empty()
        && saved
            .conditions
            .get("conditions")
            .and_then(serde_json::Value::as_array)
            .is_some_and(Vec::is_empty)
}

impl<'o, 'a, 'f, 's, H: MovementHost> MovementOwner<'o, 'a, 'f, 's, H> {
    /// Put the present position, HP, mana and conditions of every living player into the list.
    /// The place is left out when it is the last one that was written or put there. The lease of
    /// a session that came back from a House is not known in memory. It is read once, after all
    /// others are recorded.
    pub async fn record_positions(&self, journal: &ChannelJournal) {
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
        let Some(value) = self.host.present_conditions(track.actor, listed).await else {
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
}
