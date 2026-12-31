//! The positions and conditions that wait in the list of the Channel (`channel_journal`) beside the items, so
//! that both go back to the same moment after a crash. What the list cannot carry stays with the
//! periodic writer: a refill that belongs to a vocation. The residents of a House are written by
//! the same statement as there, but with every look.
use super::Captured;
use crate::durability::channel_batch::{PositionValue, SaveSession};
use crate::durability::character_condition_snapshot::CharacterConditionSnapshot;
use crate::durability::character_last_position::LAST_POSITION_WRITE_BATCH;
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{MovementHost, MovementOwner, operator_event};
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::{
    ChannelJournal, NotRecorded,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::{Saved, Track};
use std::time::Instant;

/// Since when a place is unsaved, and who holds it back.
type LeftPlace = Option<(Instant, &'static str)>;

fn older(one: LeftPlace, other: LeftPlace) -> LeftPlace {
    one.into_iter().chain(other).min()
}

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
        let (mut returned, mut housed) = (Vec::new(), Vec::new());
        // The oldest place that no look could take.
        let mut left = None;
        for (session, track) in positions.due(Instant::now(), true) {
            let listed = track.listed.or_else(|| journal.session_of(session));
            let capture = match self.capture_last_position(&track, session).await {
                Captured::At(capture) => capture,
                Captured::Held(owner) => {
                    left = older(left, self.left_place(session, &track, owner).await);
                    journal.values_left_out();
                    continue;
                }
                Captured::Vocation(_) => {
                    left = older(left, self.left_place(session, &track, "vocation").await);
                    journal.values_left_out();
                    continue;
                }
                // Its death or its end writes what it has, and waits for the list before.
                Captured::Dead | Captured::Gone => {
                    positions.stood(session, track.actor);
                    journal.values_came(session, Instant::now().into());
                    continue;
                }
            };
            // The periodic writer writes this one.
            if capture.pending_vocation_refill.is_some() {
                left = older(left, self.left_place(session, &track, "vocation").await);
                journal.values_left_out();
                continue;
            }
            if capture.house.is_some() {
                if track.holds(Saved::of(&capture.record)) {
                    positions.settled(session, track.actor, None, capture.at);
                    journal.values_came(session, capture.at.into());
                } else {
                    housed.push((session, track));
                }
                continue;
            }
            if let Some(listed) = listed {
                // The place ends what belongs to an item action, so it comes last.
                self.record_conditions(journal, listed, &track).await;
                self.record_position(journal, listed, &track, capture);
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
                self.record_conditions(journal, listed, track).await;
                self.record_position(journal, listed, track, capture.clone());
            }
        }
        if let Some((since, owner)) = left
            && journal.tells_left_out(since.into())
        {
            operator_event(&format!(
                "event=channel_save_positions_late held_by={owner}"
            ));
        }
        // A place that one player holds back is only told: it never stops the whole Channel.
        self.write_housed(journal, &housed).await;
    }

    /// The age of a place that `owner` holds back from this look: from the last look that saw it
    /// saved. `None` while the actor stands where the row has it, for then nothing can be lost.
    async fn left_place(
        &self,
        session: GameSessionId,
        track: &Track,
        owner: &'static str,
    ) -> LeftPlace {
        let actor = track.actor;
        let cell = {
            let runtime = self.runtime.lock().await;
            if let Ok(state) = runtime.house_actor_state(actor, session) {
                (state.position.x, state.position.y, state.position.floor)
            } else {
                let at = runtime.read_actor_position(actor).ok()?.position();
                (at.x, at.y, at.floor)
            }
        };
        let saved = track.written.filter(|_| !track.unsure);
        if saved.is_some_and(|saved| (saved.cell.x, saved.cell.y, saved.cell.floor) == cell) {
            self.states.last_positions.stood(session, actor);
            return None;
        }
        Some((track.unsaved_since(), owner))
    }

    /// Write the changed places in the Houses now, under the fence of their House. While the store
    /// does not take them their age holds play like that of an entry.
    async fn write_housed(&self, journal: &ChannelJournal, housed: &[(GameSessionId, Track)]) {
        let ages = housed.iter().map(|(_, track)| track.unsaved_since());
        let since = ages.min();
        // Set before the write: a look that runs out of its time is given up in the middle.
        journal.unsaved_beside(since.map(Into::into));
        let mut refused = false;
        for batch in housed.chunks(LAST_POSITION_WRITE_BATCH) {
            for (session, track) in batch {
                // Until the answer is known the row may hold either place.
                self.states.last_positions.unsettled(*session, track.actor);
            }
            let began = Instant::now();
            let (failed, unavailable) = self.write_last_position_batch(batch).await;
            if failed > 0 {
                journal.values_left_out();
            } else if !unavailable {
                for (session, _) in batch {
                    journal.values_came(*session, began.into());
                }
            }
            refused |= unavailable;
        }
        if !refused {
            journal.unsaved_beside(None);
        }
    }

    /// Put the HP, mana and conditions that a use or cast of `session` just changed behind its item
    /// action, so that one save has both. What cannot be taken now is owed until the next look at
    /// everybody has it, and the item action waits as long.
    pub async fn record_values(&self, actor: ExactActorRef, session: GameSessionId) {
        let Some(journal) = self.states.journal.get() else {
            return;
        };
        if !journal.owes_values(session) {
            return;
        }
        let positions = &self.states.last_positions;
        if let Some(track) = positions
            .tracked(session)
            .filter(|track| track.actor == actor)
            && let Some(listed) = track.listed.or_else(|| journal.session_of(session))
        {
            let since = track.unsaved_since().into();
            // The position ends what belongs to the action, so it comes last.
            self.record_conditions(journal, listed, &track).await;
            match self.capture_last_position(&track, session).await {
                Captured::At(capture)
                    if capture.house.is_none() && capture.pending_vocation_refill.is_none() =>
                {
                    let (at, saved) = (capture.at, Saved::of(&capture.record));
                    let value = PositionValue {
                        write_sequence: capture.write_sequence,
                        record: capture.record,
                    };
                    if journal.record_position_since(listed, value, since, at.into()) == Ok(true) {
                        positions.settled(session, actor, Some(saved), at);
                    }
                }
                Captured::Dead | Captured::Gone => {
                    journal.values_came(session, Instant::now().into());
                }
                Captured::At(_) | Captured::Held(_) | Captured::Vocation(_) => {
                    operator_event("event=channel_save_values_owed");
                }
            }
        } else {
            // No look finds this player, and nothing else would ever end the wait.
            operator_event("event=channel_save_values_untracked");
            journal.values_came(session, Instant::now().into());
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
        match journal.record_conditions(listed, value) {
            Ok(true) => {}
            // The list has newer ones.
            Ok(false) | Err(NotRecorded::Ended) => return,
            Err(_) => {
                journal.values_left_out();
                return;
            }
        }
        if let Ok(mut tracks) = positions.tracks.lock()
            && let Some(now) = tracks.get_mut(&listed.game_session)
            && now.actor == track.actor
        {
            now.bare = bare;
        }
    }
}
