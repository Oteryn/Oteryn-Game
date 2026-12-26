//! Core part of `gameplay_transport::quest_callbacks::court_warlock`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::boss_encounter::SourceBossReservation;
use oteryn_gameplay_quests::quest::world_callbacks::Encounter;
use std::sync::Arc;
use std::sync::Weak;

#[derive(Default)]
pub struct PublishingParties {
    pub reservations: std::sync::Mutex<Vec<PartyReservation>>,
    pub finished: tokio::sync::Notify,
}

impl PublishingParties {
    pub fn contains(&self, session: GameSessionId) -> Option<bool> {
        let parties = self.reservations.lock().ok()?;
        Some(
            parties
                .iter()
                .any(|party| party.sessions.contains(&session)),
        )
    }
}

pub struct PartyReservation {
    pub key: u64,
    pub sessions: Vec<GameSessionId>,
    pub encounter: Encounter,
}

pub struct PublishingParty {
    pub parties: Arc<PublishingParties>,
    pub key: u64,
}

impl Drop for PublishingParty {
    fn drop(&mut self) {
        self.parties
            .reservations
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|party| party.key != self.key);
        self.parties.finished.notify_waiters();
    }
}

impl PendingCallbacks {
    pub fn source_boss_blocks_entry(&self, cell: crate::content::LogicalCell) -> bool {
        let Ok(floor) = i16::try_from(cell.z) else {
            return false;
        };
        self.source_boss_reserves_position(MovementLocalPosition {
            x: cell.x,
            y: cell.y,
            floor,
        })
    }

    pub fn source_boss_reserves_position(&self, position: MovementLocalPosition) -> bool {
        self.source_boss_parties
            .reservations
            .lock()
            .map_or(true, |parties| {
                parties.iter().any(|party| {
                    super::encounter::room_contains(&party.encounter, position)
                        || party
                            .encounter
                            .players
                            .iter()
                            .any(|pad| local(pad.from) == position)
                })
            })
    }
}

pub struct PendingSourceBoss {
    pub admission: SourceBossReservation,
    pub active: Weak<()>,
    pub wire_command: Option<crate::foundation::CommandRef>,
    pub staged: super::encounter::ReservedSourceBoss,
    pub _party: PublishingParty,
    pub projection: Option<crate::map::facts::SourceBossLeverProjection>,
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub callback: Callback,
    pub key: u64,
    pub revision: u64,
    pub after: crate::map::view::EntryFacts,
    pub cause: QuestCause,
}
