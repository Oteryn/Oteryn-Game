//! LEVELUP-LIVE-1: install a committed level increase into the live actor.
//!
//! The kill settlement marks each Character whose XP award crossed a level boundary. The
//! actor's own vitals cadence then reads the committed cast facts, raises the live maxima and
//! base speed and fills health and mana (Crystal `Player::addExperience`). Without it the actor keeps
//! the admission maxima until it is admitted again.

use super::ComposedFreshAdmission;
use crate::domain::CharacterId;
use crate::foundation::{ExactActorRef, GameSessionId};
#[cfg(test)]
use crate::spell::Vocation;
#[cfg(test)]
use crate::spell::cast::CharacterCastFacts;

#[cfg(test)]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::level_up_live::LevelRefresh;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::level_up_live::install_pause;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
use oteryn_gameplay_dispatch_progression::gameplay_transport::level_up_live::island_advice;
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::level_up_live::leveled_character;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The stored cast facts of a Character, their revision and whether it has a vocation.
    pub(super) async fn loaded_cast_facts(
        &self,
        character: CharacterId,
    ) -> Option<(
        crate::spell::cast::CharacterCastFacts,
        crate::domain::CharacterRevision,
        bool,
    )> {
        use super::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
        match load_character_cast_facts(self.root, self.character, character).await {
            CastFactsLoad::Ready {
                facts,
                character_revision,
            } => Some((facts, character_revision, true)),
            CastFactsLoad::NoVocation {
                facts,
                character_revision,
            } => Some((facts, character_revision, false)),
            CastFactsLoad::Unavailable => None,
        }
    }

    pub(super) async fn refresh_level_up_vitals(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        self.progression()
            .refresh_level_up_vitals(actor, session)
            .await;
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn the_oracle_is_named_once_and_only_without_a_vocation() {
        let facts = |vocation, level| CharacterCastFacts {
            vocation,
            level,
            magic_level: 0,
            max_health: 185,
            max_mana: 90,
            max_soul: 100,
        };
        let advice = island_advice(&facts(Vocation::None, 8)).expect("advice");
        assert!(advice.ends_with("in Rookgaard before you advance to level 10!"));
        assert!(!advice.contains("  "));
        assert!(island_advice(&facts(Vocation::None, 7)).is_none());
        assert!(island_advice(&facts(Vocation::None, 9)).is_none());
        assert!(island_advice(&facts(Vocation::Knight, 8)).is_none());
    }

    #[test]
    fn marks_dedupe_and_unmark_exactly_one_character() {
        let refresh = LevelRefresh::default();
        let id = |last| {
            let mut bytes = [0x11; 16];
            bytes[6] = 0x70;
            bytes[8] = 0x80;
            bytes[15] = last;
            CharacterId::from_bytes(bytes).expect("UUIDv7")
        };
        let (a, b) = (id(1), id(2));
        refresh.mark([a, a, b]);
        refresh.unmark(a);
        assert!(!refresh.is_marked(a));
        assert!(refresh.is_marked(b));
    }

    #[test]
    fn activity_refresh_moves_only_its_character_and_retry_keeps_new_destination_work()
    -> Result<(), String> {
        let character = |last| {
            let mut bytes = [0x11; 16];
            bytes[6] = 0x70;
            bytes[8] = 0x80;
            bytes[15] = last;
            CharacterId::from_bytes(bytes).map_err(|error| format!("{error:?}"))
        };
        let (a, b, c) = (character(1)?, character(2)?, character(3)?);
        let source = LevelRefresh::default();
        let destination = LevelRefresh::default();
        source.mark([a, b]);
        destination.mark([c]);
        source
            .transfer_activity(&destination, a)
            .map_err(|_| "move refresh")?;
        assert!(!source.is_marked(a));
        assert!(source.is_marked(b));
        assert!(destination.is_marked(a));
        assert!(destination.is_marked(c));
        destination.unmark(a);
        source
            .transfer_activity(&destination, a)
            .map_err(|_| "retry refresh")?;
        assert!(
            !destination.is_marked(a),
            "a consumed source notification is not reissued"
        );
        destination.mark([a]);
        source
            .transfer_activity(&destination, a)
            .map_err(|_| "retry after newer mark")?;
        assert!(destination.is_marked(a));
        Ok(())
    }
}
