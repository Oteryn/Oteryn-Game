//! ADM-G9 source observations for the ADM-G8 spool adapter.

use crate::durability::character_death::{PlayerDeathOccurrence, PublicDeathCause};
use crate::foundation::{ChannelId, NodeId, WorldId};

/// Accepts best-effort observations from the Game owner. Implementations must
/// return without waiting on capacity, a durable write, or a consumer.
pub trait AnalyticsSpool: Send + Sync {
    fn try_record(&self, observation: Observation);
}

/// In-process source facts. ADM-G8 owns their encoded representation,
/// idempotency key, ordering, delivery, and drop accounting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Observation {
    pub world_id: WorldId,
    pub channel_id: ChannelId,
    pub node_id: NodeId,
    pub source_occurrence: PlayerDeathOccurrence,
    pub event: Event,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    PlayerDied { cause: Cause, level: u32 },
    LevelChanged { level_before: u32, level_after: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    Player,
    Creature,
    Unknown,
}

impl Cause {
    pub(super) fn from_public(cause: Option<&PublicDeathCause>) -> Self {
        match cause {
            Some(PublicDeathCause::Player { .. } | PublicDeathCause::PlayerSession { .. }) => {
                Self::Player
            }
            Some(
                PublicDeathCause::Creature { .. }
                | PublicDeathCause::UnidentifiedCreature
                | PublicDeathCause::Unpublishable { .. },
            ) => Self::Creature,
            None => Self::Unknown,
        }
    }
}

impl super::ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn observe_committed_death(
        &self,
        death: &crate::durability::character_death::CommittedCharacterDeath,
        cause: Cause,
    ) {
        let Some(spool) = &self.analytics_spool else {
            return;
        };
        let event = Observation {
            world_id: death.death_cell.runtime_scope.world_id(),
            channel_id: self.channel_id,
            node_id: self.holder.fact().node_id(),
            source_occurrence: death.occurrence,
            event: Event::PlayerDied {
                cause,
                level: death.level_before,
            },
        };
        spool.try_record(event);
        if death.level_before != death.level_after {
            spool.try_record(Observation {
                event: Event::LevelChanged {
                    level_before: death.level_before,
                    level_after: death.level_after,
                },
                ..event
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analytics_spool_cause_reduces_native_provenance_to_a_class() {
        let player = PublicDeathCause::PlayerSession {
            game_session_id: [1; 16],
        };
        let creature = PublicDeathCause::UnidentifiedCreature;
        assert_eq!(Cause::from_public(Some(&player)), Cause::Player);
        assert_eq!(Cause::from_public(Some(&creature)), Cause::Creature);
        assert_eq!(Cause::from_public(None), Cause::Unknown);
    }
}
