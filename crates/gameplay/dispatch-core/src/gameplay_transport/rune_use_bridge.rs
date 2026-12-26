//! Core part of `gameplay_transport::rune_use_bridge`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::foundation::ChannelRuntimeV1;
use oteryn_protocol_oteryn::world_object::UseIntent;
use oteryn_protocol_oteryn::world_object::encode_item_use_intent;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

/// The exact original USE and resolved creature survive native pending/replay handling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyRuneUse {
    pub original: UseIntent,
    pub creature: Option<EntityRef>,
    pub fence: crate::durability::item_transfer::CurrentCharacterItemFence,
}

impl LegacyRuneUse {
    pub fn targets_player(&self, runtime: &ChannelRuntimeV1, selected: u64) -> bool {
        self.creature.is_some_and(|resolved| {
            let matches_request = match self.original.use_with {
                Some(wanted) => wanted == resolved,
                None => self.original.use_with_position.is_some(),
            };
            matches_request
                && runtime
                    .visible_players_and_npcs()
                    .players
                    .iter()
                    .any(|player| {
                        u64::from(player.actor.actor_local_id()) == selected
                            && player.actor.placement_identity() == resolved.identity
                            && player.generation == resolved.generation
                    })
        })
    }

    pub fn targets_protected_actor(&self, runtime: &ChannelRuntimeV1, selected: u64) -> bool {
        self.original
            .use_with
            .zip(self.creature)
            .is_some_and(|(wanted, resolved)| {
                wanted == resolved
                    && runtime
                        .placed_actor_named(resolved.identity)
                        .is_some_and(|actor| {
                            u64::from(actor.actor_local_id()) == selected
                                && actor.actor_local_generation() == resolved.generation
                                && runtime.contains_live_creature(actor)
                                && runtime.is_protected_boss_actor(actor)
                        })
            })
    }

    pub fn binding(
        &self,
    ) -> Result<Vec<u8>, oteryn_protocol_oteryn::world_object::WorldObjectError> {
        // The original was decoded by the same bounded codec at ingress.
        encode_item_use_intent(&self.original)
    }
}
