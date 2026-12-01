//! Shared checks for admission and publication of callback effects.
use crate::{BundleMap, ChannelRuntimeV1, UseDisposition, foundation};
use foundation::{ExactActorRef, GameSessionId, MovementPositionSnapshot};
use oteryn_gameplay_dispatch_core::questcb_seam::QuestCallbackSpellState;
use oteryn_gameplay_durability::durability::character_progression::CurrentCharacterGameplayFence;
use oteryn_gameplay_world::map::{facts::QuestCallbackProjection, view::MapFacts};

pub fn nest_creature(draw: u8) -> Option<&'static str> {
    match draw {
        61..=70 => Some("oteryn:creature.spider"),
        71..=80 => Some("oteryn:creature.larva"),
        81..=90 => Some("oteryn:creature.scarab"),
        91..=100 => Some("oteryn:creature.tarantula"),
        _ => None,
    }
}

pub fn shared_projection_target(
    projection: Option<&QuestCallbackProjection>,
    source: u64,
) -> Result<Option<u64>, UseDisposition> {
    // An unknown acknowledgement keeps the affected placement reserved for replay.
    Ok(match projection {
        Some(QuestCallbackProjection::MerchantTrap { barricade, .. }) => match barricade {
            Some((at, _)) => {
                Some(crate::map::view::placement_key(*at, 0).ok_or(UseDisposition::Rejected)?)
            }
            None => Some(source),
        },
        Some(
            QuestCallbackProjection::ReleaseMerchant { .. }
            | QuestCallbackProjection::TimedRemoval { .. },
        ) => Some(source),
        Some(QuestCallbackProjection::TimedTransform { .. }) => Some(source),
        Some(QuestCallbackProjection::TimedTargetTransform { key, .. }) => Some(*key),
        Some(QuestCallbackProjection::TimedPassages { entries, .. }) if entries.len() == 1 => {
            entries.first().map(|entry| entry.key)
        }
        _ => None,
    })
}

pub fn refresh_source_reset(projection: Option<&mut QuestCallbackProjection>, published_due: u64) {
    if let Some(
        QuestCallbackProjection::TimedTransform { due, .. }
        | QuestCallbackProjection::TimedRemoval { due, .. }
        | QuestCallbackProjection::TimedAmphoras { due, .. }
        | QuestCallbackProjection::Scene {
            source_reset: Some((due, _)),
            ..
        }
        | QuestCallbackProjection::ReadsetTransforms {
            reset: Some((due, _)),
            ..
        },
    ) = projection
    {
        *due = published_due;
    }
}

pub struct CallbackFence {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub position: MovementPositionSnapshot,
    pub key: u64,
    pub revision: u64,
    pub character: CurrentCharacterGameplayFence,
    pub lease: Option<crate::foundation::CharacterLease>,
}

impl CallbackFence {
    pub fn current(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &impl QuestCallbackSpellState,
        map: &BundleMap,
    ) -> bool {
        let f = self.character;
        runtime.owner_fence().is_ok()
            && runtime.binding().runtime_scope() == f.runtime_scope
            && runtime.binding().scope_generation() == f.scope_ownership_generation
            && runtime.read_actor_position(self.actor) == Ok(self.position)
            && map.facts.object_revision(self.key) == self.revision
            && runtime
                .player_control_facts(self.actor, self.session)
                .is_ok_and(|facts| facts.control_loss.is_none())
            && states.callback_spell_ready(
                runtime,
                self.actor,
                self.session,
                f.connection_generation.get(),
            )
            && self.lease_current(runtime)
    }

    pub fn lease_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        runtime.unfenced_player_lease(self.actor, self.session) == Ok(self.lease)
    }
}

#[cfg(test)]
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
