//! Durable callback commit followed by its prepared map effects.
#[cfg(test)]
use crate::map::facts::QuestCallbackProjection;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::execute::{
    nest_creature, refresh_source_reset, shared_projection_target,
};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    fn nest_draws_match_the_four_equiprobable_source_spawns() {
        assert_eq!(nest_creature(60), None);
        for (draw, species) in [
            (61, "spider"),
            (71, "larva"),
            (81, "scarab"),
            (91, "tarantula"),
        ] {
            assert_eq!(
                nest_creature(draw),
                Some(format!("oteryn:creature.{species}").as_str())
            );
        }
    }

    #[test]
    fn timed_removal_reserves_source_and_resets_at_publication() {
        let mut projection = QuestCallbackProjection::TimedRemoval {
            due: 100,
            restore: crate::map::view::EntryFacts {
                definition: oteryn_protocol_oteryn::world_map::MapDefinition::Item(
                    std::num::NonZeroU32::MIN,
                ),
                terrain_kind: None,
                appearance_id: 132,
                blocks_projectile: false,
                pickupable: false,
                bound: true,
                count: 1,
                sub_type: 0,
            },
        };
        assert_eq!(
            shared_projection_target(Some(&projection), 42),
            Ok(Some(42))
        );
        refresh_source_reset(Some(&mut projection), 200);
        assert!(matches!(
            projection,
            QuestCallbackProjection::TimedRemoval { due: 200, .. }
        ));
    }
}
