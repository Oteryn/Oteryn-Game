//! Core part of `gameplay_transport::player_typing`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use oteryn_protocol_oteryn::chat::ChatSpeaker;
use oteryn_protocol_oteryn::player_typing::TypingUpdate;
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use std::collections::HashMap;
use std::num::NonZeroU64;
use std::sync::Mutex;

pub struct TypingSession {
    pub connection_generation: u64,
    pub selected: bool,
    /// At most one unsent state per selected live speaker. The session capacity
    /// therefore bounds this map, even if a recipient stops consuming updates.
    pub pending: HashMap<GameSessionId, TypingUpdate>,
    delivered_starts: HashMap<GameSessionId, ChatSpeaker>,
}

#[derive(Default)]
pub struct TypingRuntime(pub Mutex<HashMap<GameSessionId, TypingSession>>);

impl TypingRuntime {
    /// The caller holds the Channel runtime lock through selection. Terminal
    /// retirement removes the actor under that lock before forgetting this entry.
    pub fn admit(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: u64,
        selected: bool,
    ) {
        if runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
        {
            self.select(session, generation, selected);
        }
    }

    pub fn select(&self, session: GameSessionId, generation: u64, selected: bool) {
        if generation == 0 {
            return;
        }
        let Ok(mut sessions) = self.0.lock() else {
            return;
        };
        if sessions
            .get(&session)
            .is_some_and(|entry| entry.connection_generation > generation)
        {
            return;
        }
        sessions.remove(&session);
        for entry in sessions.values_mut() {
            entry.pending.remove(&session);
            // A replacement snapshot resets the speaker's state. Spectators
            // that already received a start need an explicit stop.
            if let Some(&speaker) = entry.delivered_starts.get(&session) {
                entry.pending.insert(
                    session,
                    TypingUpdate {
                        speaker,
                        typing: false,
                    },
                );
            }
        }
        // An unselected admission still fences delayed older snapshots. One
        // entry per current admitted actor stays bounded until terminal forget.
        sessions.insert(
            session,
            TypingSession {
                connection_generation: generation,
                selected,
                pending: HashMap::new(),
                delivered_starts: HashMap::new(),
            },
        );
    }

    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.0.lock() {
            sessions.remove(&session);
            for entry in sessions.values_mut() {
                entry.pending.remove(&session);
                entry.delivered_starts.remove(&session);
            }
        }
    }

    pub fn next(&self, session: GameSessionId, generation: u64) -> Option<TypingUpdate> {
        let mut sessions = self.0.lock().ok()?;
        let entry = sessions.get_mut(&session)?;
        if !entry.selected || entry.connection_generation != generation {
            return None;
        }
        let speaker = entry.pending.keys().next().copied()?;
        let update = entry.pending.remove(&speaker)?;
        if update.typing {
            entry.delivered_starts.insert(speaker, update.speaker);
        } else {
            entry.delivered_starts.remove(&speaker);
        }
        Some(update)
    }

    /// Called under the Channel runtime lock. No lock here crosses an await.
    pub fn broadcast(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: u64,
        typing: bool,
    ) -> bool {
        if !runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
        {
            return false;
        }
        let Some((bound_actor, position)) = runtime
            .positioned_player_for_session(session)
            .ok()
            .flatten()
        else {
            return false;
        };
        if bound_actor != actor {
            return false;
        }
        let Some(actor_generation) = runtime
            .visible_players_and_npcs()
            .players
            .iter()
            .find(|entry| entry.actor == actor)
            .and_then(|entry| NonZeroU64::new(entry.generation))
        else {
            return false;
        };
        let position = position.position();
        let source = ActorPosition {
            x: position.x,
            y: position.y,
            floor: position.floor,
        };
        let update = TypingUpdate {
            speaker: ChatSpeaker {
                identity: actor.placement_identity(),
                generation: actor_generation,
            },
            typing,
        };
        let Ok(mut sessions) = self.0.lock() else {
            return false;
        };
        if !sessions
            .get(&session)
            .is_some_and(|entry| entry.selected && entry.connection_generation == generation)
        {
            return false;
        }
        let places = runtime.positioned_players_by_session().unwrap_or_default();
        for (recipient, entry) in sessions.iter_mut() {
            if !entry.selected {
                continue;
            }
            let Some(position) = places.get(recipient) else {
                continue;
            };
            let position = position.position();
            if observes(
                source,
                ActorPosition {
                    x: position.x,
                    y: position.y,
                    floor: position.floor,
                },
            ) {
                entry.pending.insert(session, update);
            }
        }
        true
    }
}

/// Donor map_const.hpp:20-27: viewport (8+3,6+5), surface 7, floor span 2,
/// 16 floors. Spectators use the speaker's floor, not the observer's viewport.
pub fn observes(source: ActorPosition, observer: ActorPosition) -> bool {
    if !(0..=15).contains(&source.floor) || !(0..=15).contains(&observer.floor) {
        return false;
    }
    let (low, high) = match source.floor {
        8..=15 => ((source.floor - 2).max(0), (source.floor + 2).min(15)),
        6 => (0, 8),
        7 => (0, 9),
        _ => (0, 7),
    };
    let offset = i64::from(source.floor) - i64::from(observer.floor);
    (low..=high).contains(&observer.floor)
        && (i64::from(observer.x) - offset - i64::from(source.x)).abs() <= 11
        && (i64::from(observer.y) - offset - i64::from(source.y)).abs() <= 11
}
