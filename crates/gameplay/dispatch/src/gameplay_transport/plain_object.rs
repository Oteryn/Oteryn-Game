//! Doors, keys, ladders, holes and rope spots used from the memory of the Channel (channel memory save
//! design 8.3, step 9).
//!
//! Such a use reads and changes only what the Channel holds: the map, the position, the level
//! and the quest copy of the session. It does not touch a carried item, so it waits for no save
//! and asks the database nothing. An object that a quest, a reward or a passage of its own
//! claims is left to its owner and its transaction, and so is everything on a House tile.
use super::composed_admission::current_item_actor;
use super::connection::{UseCommand, UseOutcome};
use super::item_view::ItemKey;
use super::world_map::{MapTargetRefusal, MapViewSource, resolve_map_target};
use super::{ComposedFreshAdmission, item_transform, quest_callbacks};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::ExactActorRef;
use crate::map::boot::BundleMap;
use crate::map::view::MapFacts;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
};

pub(super) fn answered(disposition: UseDisposition) -> UseOutcome {
    UseOutcome {
        disposition,
        ..UseOutcome::rejected()
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// One USE of a plain map object. `None`: nothing has happened, and the owners decide.
    pub(super) async fn use_map_object_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Option<UseOutcome> {
        let session = command.game_session_id;
        let fence = command
            .item_fence
            .filter(|fence| fence.game_session_id == session)?;
        // A session without a list keeps the owners that prove everything in the database.
        self.journal_of(&fence)?;
        if intent.use_with.is_some() || intent.use_with_position.is_some() {
            return None;
        }
        let object = match (&intent.target, &intent.use_with_map_item) {
            (UseTarget::WorldObject(object), None) => Some(object),
            (UseTarget::Item(_), None) => {
                return self
                    .use_torch_from_memory(actor, command, intent, source)
                    .await;
            }
            (UseTarget::Item(_) | UseTarget::ItemByDefinition(_), Some(_)) => None,
            _ => return None,
        };
        // The object may have changed by the first run of the same command.
        if let Some((disposition, potion_utterance)) = self.repeated_use(actor, command).await {
            return Some(UseOutcome {
                potion_utterance,
                ..answered(disposition)
            });
        }
        let map = self.bundle_map()?;
        if self
            .rooms()
            .gate_source_world()
            .is_some_and(|room| room.source_world().is_some())
            || self.states.dawnport_departures.held(session)
        {
            return None;
        }
        let outcome = match object {
            Some(object) => {
                self.use_plain_object(actor, command, fence, map, object)
                    .await?
            }
            None => {
                let key = match (&intent.use_with_map_item, source) {
                    (Some(MapUseTarget::Object(door)), Some(ItemKey::Instance(key))) => {
                        self.use_bundle_key_from_memory(actor, command, key, door)
                            .await
                    }
                    _ => None,
                };
                match key {
                    Some(outcome) => outcome,
                    None => {
                        self.climb_from_memory(actor, command, fence, intent, (source, target))
                            .await?
                    }
                }
            }
        };
        if outcome.disposition == UseDisposition::Committed {
            {
                let (runtime, mut states) = self.runtime_with_spell_states().await;
                states
                    .item_uses
                    .used(&runtime, actor, session, command.command_id);
            }
            self.complete_consumable(command, outcome.disposition);
        }
        // Nothing stored was written for the Character, so what a step reads is still right.
        self.states.owner_copies.keep_after_command(session);
        Some(outcome)
    }

    async fn use_plain_object(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        fence: CurrentCharacterItemFence,
        map: &BundleMap,
        object: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        let doors = map.facts.doors();
        let door = {
            let (runtime, states) = self.runtime_with_spell_states().await;
            if !current_item_actor(&runtime, &states, actor, fence) {
                return None;
            }
            let facts = map.facts.pinned();
            let generation = runtime.content_pin().client_artifact_digest();
            let source = MapViewSource {
                overlay: &map.overlay,
                facts: &facts,
                content_generation: generation,
                reset_epoch: self.reset_epoch,
            };
            let resolved = match resolve_map_target(&source, object, |_| None::<()>) {
                Ok(resolved) => resolved,
                // The second click on a door that has moved since.
                Err(MapTargetRefusal::Use(UseDisposition::StaleState))
                    if object
                        .placement
                        .get(32..40)
                        .and_then(|bytes| bytes.try_into().ok())
                        .is_some_and(|key| doors.contains(u64::from_be_bytes(key))) =>
                {
                    return Some(answered(UseDisposition::StaleState));
                }
                Err(_) => return None,
            };
            let key = resolved.placement_key;
            if facts.house_tile(resolved.pos)
                || quest_callbacks::claims_use(self, map, resolved.pos, key)
            {
                return None;
            }
            let door = doors.contains(key);
            if door {
                // Some doors are turned by the durable writer of map objects.
                let at = runtime.read_actor_position(actor).ok()?;
                let at = quest_callbacks::native(at.position())?;
                let native = self.active_generation?.native_gameplay()?;
                if item_transform::plan_rotation(
                    map,
                    native,
                    generation,
                    self.reset_epoch,
                    at,
                    object,
                    false,
                )
                .is_some()
                {
                    return None;
                }
            }
            door
        };
        if door && self.bears_reward(map, object) {
            return None;
        }
        // The same owners in the same order as without a list. Each tells a foreign object apart
        // from the loaded map.
        if let Some(outcome) = self
            .use_bundle_dropdown(actor, command, Some(object), None)
            .await
        {
            return Some(outcome);
        }
        if let Some(outcome) = self.use_bundle_ladder(actor, command, map, object).await {
            return Some(outcome);
        }
        if let Some(outcome) = self
            .use_native_bundle_ladder(actor, command, map, object)
            .await
        {
            return Some(outcome);
        }
        if door {
            return Some(self.use_bundle_door(actor, command, map, object).await);
        }
        None
    }
}
