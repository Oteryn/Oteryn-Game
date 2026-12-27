//! Mirror of `gameplay_transport::quest_callbacks::scene_items` in `oteryn-gameplay-dispatch`.

use crate::content::ReferenceItemField;
use crate::durability::DurabilityError;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::item_loop_move::{LoopDestination, SourceSceneItemMove, SourceSceneReceipt};
use crate::durability::quest_world_callback::QuestWorldContext;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::quest_callbacks::hex;
use crate::map::boot::BundleMap;
use crate::map::overlay::{AddedItem, TilePos};
use crate::map::view::{EntryFacts, MapFacts};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scene_items::{
    SceneKey, SceneReceiptIntent,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{
    local, matches, native, tile,
};
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::time::Duration;
pub mod movement;

/// Item, source tile, destination tile and the exact ground definition a
/// single-item ground move must still find at commit.
pub type SceneItem = (
    ItemKey,
    TilePos,
    TilePos,
    Option<crate::durability::item_mint::TypedDefinitionRef>,
);

pub const SCENE_RESOLUTION_BUDGET: Duration = Duration::from_secs(2);

pub struct ScenePublication {
    pub map: crate::map::facts::PreparedSceneClose,
    pub expected: MovementPositionSnapshot,
    pub revision: u64,
    pub after: EntryFacts,
    pub fresh_effects: bool,
    pub success_message: Option<String>,
}

pub struct PreparedSceneItems {
    pub fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    pub moves: Vec<SourceSceneItemMove>,
    pub destinations: Vec<(ItemKey, WorldTilePosition)>,
    pub close: bool,
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::too_many_arguments)]
    pub async fn prepare_scene_items(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        callback: &Callback,
        key: u64,
        revision: u64,
        fence: Option<CurrentCharacterGameplayFence>,
    ) -> Result<Option<PreparedSceneItems>, UseDisposition> {
        let refusal = UseDisposition::Rejected;
        let Some(scene) = callback
            .effects
            .scene
            .as_ref()
            .filter(|s| s.relocate_items_close || s.ground_move.is_some())
        else {
            return Ok(None);
        };
        let Some((position, ordinal)) = crate::map::view::placement_of(key) else {
            return Err(refusal);
        };
        let Some(base) = map
            .overlay
            .base()
            .tile(position.x, position.y, position.floor)
        else {
            return Err(refusal);
        };
        let Some(id) = base
            .ids()
            .iter()
            .zip(base.depths())
            .filter(|(_, d)| **d == 0)
            .nth(usize::from(ordinal))
            .map(|(id, _)| *id)
        else {
            return Err(refusal);
        };
        let Some(facts) = map.facts.base_entry(position, ordinal, id) else {
            return Err(refusal);
        };
        let close = crate::gameplay_transport::quest_callbacks::scene::closes_scene(
            map,
            callback,
            facts.appearance_id,
        )?;
        if (close && !scene.relocate_items_close) || (!close && scene.ground_move.is_none()) {
            return Ok(None);
        }
        let Some(native_state) = self.active_generation.and_then(|g| g.native_gameplay()) else {
            return Err(refusal);
        };
        let (index, context, generation) = {
            let runtime = self.runtime.lock().await;
            let Ok(expected) = runtime.read_actor_position(actor) else {
                return Err(refusal);
            };
            if map.facts.object_revision(key) != revision
                || !runtime
                    .player_control_facts(actor, command.game_session_id)
                    .is_ok_and(|f| f.control_loss.is_none())
                || !native(expected.position()).is_some_and(|at| {
                    oteryn_gameplay_dispatch_core::gameplay_transport::map_door::reachable(
                        at, position,
                    )
                })
            {
                return Err(refusal);
            }
            let Some(index) =
                oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(
                    &runtime,
                    self.active_generation,
                )
            else {
                return Err(refusal);
            };
            (
                index,
                QuestWorldContext {
                    map_revision: crate::map::overlay::map_revision(map.overlay.base()),
                    content_revision: format!(
                        "sha256:{}",
                        hex(&runtime.content_pin().server_artifact_digest())
                    ),
                    placement_context: runtime.content_pin().frame_binding_digest().to_vec(),
                    reset_epoch: self.reset_epoch,
                    actor_placement: actor.placement_identity(),
                    movement_revision: expected.revision(),
                    party: Vec::new(),
                },
                runtime.binding().scope_generation().get(),
            )
        };
        let Some(ground) = self.host.loop_ground(map.overlay.base(), Some(index)).await else {
            return Err(refusal);
        };
        let movable = |facts: &EntryFacts| {
            let oteryn_protocol_oteryn::world_map::MapDefinition::Item(reference) =
                facts.definition
            else {
                return false;
            };
            let Some((key, revision)) = index.definition_at(reference) else {
                return false;
            };
            native_state
                .item_policy(key, revision)
                .is_some_and(|policy| {
                    matches!(&policy.record().semantics.physical,
                    ReferenceItemField::Known(physical)
                    if physical.movable == ReferenceItemField::Known(true))
                })
        };
        let mut items = Vec::new();
        if let Some(movement) = &scene.ground_move {
            let from = tile(movement.from);
            let to = tile(movement.to);
            if map.facts.house_tile(from) || map.facts.house_tile(to) {
                return Err(refusal);
            }
            let mut matches = ground
                .overlay()
                .tile(from)
                .into_iter()
                .flat_map(|tile| tile.added())
                .filter_map(|entry| {
                    let AddedItem::Ground(item) = entry.item() else {
                        return None;
                    };
                    let facts = ground.facts(&map.facts).added_entry(entry.item())?;
                    (facts.appearance_id == movement.appearance
                        && item.runtime_scope_ownership_generation == generation
                        && movable(&facts))
                    .then_some(item)
                });
            let item = matches.next().ok_or(refusal)?;
            if matches.next().is_some() {
                return Err(refusal);
            }
            items.push((
                ItemKey::Instance(item.item_instance_id),
                from,
                to,
                Some(item.definition.clone()),
            ));
        }
        for movement in &scene.evacuate_close {
            let from = tile(movement.from);
            let to = tile(movement.players_to);
            let Some(entries) = oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::special_movement::tile_entries(
                map,
                local(movement.from),
            ) else {
                return Err(refusal);
            };
            for (key, facts) in entries.entries {
                if !movable(&facts) {
                    continue;
                }
                let Some((_, ordinal)) = crate::map::view::placement_of(key) else {
                    return Err(refusal);
                };
                let Some(pending) = self.states.loop_ground.pending_origin(key) else {
                    return Err(refusal);
                };
                if pending.is_some() {
                    return Err(refusal);
                }
                if !ground
                    .overlay()
                    .tile(from)
                    .is_some_and(|tile| tile.is_hidden(ordinal))
                {
                    items.push((
                        ItemKey::MapBase {
                            bundle_digest: map.overlay.base().digest(),
                            placement_key: key,
                            reset_epoch: self.reset_epoch,
                        },
                        from,
                        to,
                        None,
                    ));
                }
            }
            if let Some(tile) = ground.overlay().tile(from) {
                for entry in tile.added() {
                    if let AddedItem::Ground(item) = entry.item() {
                        let Some(facts) = ground.facts(&map.facts).added_entry(entry.item()) else {
                            return Err(refusal);
                        };
                        if movable(&facts) {
                            items.push((ItemKey::Instance(item.item_instance_id), from, to, None));
                        }
                    }
                }
            }
        }
        if items.is_empty() {
            return Ok(None);
        }
        // Stateless scenes need Character authority only when moving item custody.
        let fence = match fence {
            Some(fence) => fence,
            None => match self.current_quest_fence(command.game_session_id).await {
                Ok(Some(fence)) => fence,
                _ => return Err(refusal),
            },
        };
        let Some(catalogue) = self.quest_catalogue.as_ref() else {
            return Err(refusal);
        };
        if command.item_fence != Some(fence.item_fence()) {
            return Err(refusal);
        }
        if !matches!(
            self.root
                .check_character_world_callback(
                    self.character,
                    self.holder,
                    fence,
                    &callback.key,
                    std::sync::Arc::clone(catalogue),
                    permit,
                    context.clone(),
                    self.active_generation
                        .and_then(|generation| generation.native_gameplay()),
                )
                .await,
            Ok(true)
        ) {
            #[cfg(any(test, feature = "test-support"))]
            eprintln!("QUEST_SCENE_ITEMS_REFUSED durable_gates");
            return Err(refusal);
        }
        self.host
            .prepare_scene_item_batch(
                map,
                native_state,
                index,
                command,
                key,
                fence.item_fence(),
                &context,
                items,
                scene.ground_move.is_some(),
                close,
            )
            .await
            .map(Some)
    }

    pub fn scene_receipt_key(&self, map: &BundleMap, key: u64) -> SceneKey {
        (map.overlay.base().digest(), self.reset_epoch, key)
    }

    pub fn scene_receipt_pending(&self, map: &BundleMap, key: u64) -> bool {
        self.states
            .quest_callbacks
            .scene_item_receipts
            .0
            .lock()
            .map_or(true, |records| {
                records.contains_key(&self.scene_receipt_key(map, key))
            })
    }

    pub async fn reconcile_pending_scene_items(&self, map: &BundleMap, key: u64) -> bool {
        self.reconcile_parked_scene_items(self.scene_receipt_key(map, key), None)
            .await
    }

    pub async fn reconcile_scene_receipts_for_session(&self, session: GameSessionId) -> bool {
        let keys = match self.states.quest_callbacks.scene_item_receipts.0.lock() {
            Ok(records) => records
                .iter()
                .filter(|(_, (intent, _))| intent.command.game_session_id() == session)
                .map(|(&key, _)| key)
                .collect::<Vec<_>>(),
            Err(_) => return false,
        };
        for key in keys {
            if !self.reconcile_parked_scene_items(key, None).await {
                return false;
            }
        }
        true
    }

    pub async fn reconcile_parked_scene_items(
        &self,
        key: SceneKey,
        permit: Option<&SpellLanePermit>,
    ) -> bool {
        let mut attempt = match self
            .states
            .quest_callbacks
            .scene_item_receipts
            .claim(key, None)
        {
            Ok(Some(attempt)) => attempt,
            Ok(None) => return true,
            Err(()) => return false,
        };
        let original = attempt.intent.original_use;
        let ingress = &self.states.command_ingress;
        if original.is_some_and(|original| ingress.pending(original)) {
            return false;
        }
        let disposition = match self.read_scene_item_receipt(&attempt.intent).await {
            Ok(SourceSceneReceipt::Committed) if attempt.intent.opening.is_some() => {
                if !self
                    .republish_scene_opening(key, &attempt.intent, permit)
                    .await
                {
                    return false;
                }
                UseDisposition::Committed
            }
            Ok(SourceSceneReceipt::Committed)
                if let Some(arrival) = attempt.intent.ground_arrival =>
            {
                let Some(map) = self
                    .bundle_map()
                    .filter(|map| self.scene_receipt_key(map, key.2) == key)
                else {
                    return false;
                };
                let acquired;
                let permit = match permit {
                    Some(permit) => permit,
                    None => {
                        acquired = self.host.spell_lane_permit().await;
                        let Ok(permit) = &acquired else {
                            return false;
                        };
                        permit
                    }
                };
                // The durable MOVE already committed. When the actor can no longer
                // arrive (lease gone, moved away, dead), only the teleport is skipped
                // and the receipt settles; a state that can clear is retried.
                if self
                    .publish_ground_scene_arrival(map, permit, arrival)
                    .await
                    .is_none()
                    && !self.ground_arrival_lost(arrival).await
                {
                    return false;
                }
                UseDisposition::Committed
            }
            Ok(SourceSceneReceipt::Committed | SourceSceneReceipt::Absent) => {
                UseDisposition::Rejected
            }
            _ => return false,
        };
        self.states.loop_ground.invalidate();
        if let Some(original) = original
            && ingress.reconcilable(original)
            && ingress
                .complete_quest_callback(original, disposition)
                .is_none()
        {
            return false;
        }
        attempt.settled = true;
        true
    }

    /// The original actor already authorized the durable MOVE. Recovery installs
    /// only the shared map result under the same scope, map and content pins.
    pub async fn republish_scene_opening(
        &self,
        key: SceneKey,
        intent: &SceneReceiptIntent,
        permit: Option<&SpellLanePermit>,
    ) -> bool {
        let (Some(opening), Some(map), LoopDestination::Ground(destination)) = (
            &intent.opening,
            self.bundle_map(),
            &intent.request.destination,
        ) else {
            return false;
        };
        if self.scene_receipt_key(map, key.2) != key {
            return false;
        }
        let acquired;
        let permit = match permit {
            Some(permit) => permit,
            None => {
                acquired = self.host.spell_lane_permit().await;
                let Ok(permit) = &acquired else {
                    return false;
                };
                permit
            }
        };
        let runtime = self.runtime.lock().await;
        if runtime.owner_fence().is_err()
            || permit
                .check_scope(runtime.binding().runtime_scope())
                .is_err()
            || runtime.binding().scope_generation().get() != opening.generation
            || format!(
                "sha256:{}",
                hex(&runtime.content_pin().server_artifact_digest())
            ) != destination.content_revision
            || runtime.content_pin().frame_binding_digest().as_slice()
                != destination.placement_context.as_slice()
        {
            return false;
        }
        let Some(callback) = self
            .host
            .callback_content()
            .iter()
            .find(|entry| entry.key == opening.callback)
        else {
            return false;
        };
        let Ok(projection) = self.prepare_quest_scene(map, callback, false) else {
            return false;
        };
        let Some(scene) = map.facts.stage_scene(
            key.2,
            opening.revision,
            opening.after,
            &[],
            &[],
            projection.as_ref(),
            false,
        ) else {
            return false;
        };
        scene.publish();
        true
    }

    pub async fn read_scene_item_receipt(
        &self,
        intent: &SceneReceiptIntent,
    ) -> Result<SourceSceneReceipt, DurabilityError> {
        self.root
            .reconcile_source_scene_move(
                self.character,
                intent.character,
                intent.command,
                &intent.request,
            )
            .await
    }
}
