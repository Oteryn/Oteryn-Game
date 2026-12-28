//! Source map harvesting through ordinary object USE and the existing map-item handle.

use crate::durability::DurabilityError;
use crate::durability::item_craft::{MapHarvestOperand, MapHarvestRequest};
use crate::durability::terrain_tool::{MapMutation, TerrainScope};
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
#[cfg(any(test, feature = "test-support"))]
use crate::gameplay_transport::item_craft::{
    HARVEST_INITIAL_READ_BARRIER, test_event_craft_writer,
};
use crate::map::overlay::TilePos;
use crate::map::view;
use crate::map::view::{MapEntryKey, MapFacts};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::{
    NativeItemWeights, pinned_index,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt;
use oteryn_gameplay_items::event_planting as fishing;
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};

pub enum Target<'a> {
    Object(&'a WorldObjectTarget),
    Handle(Option<ItemKey>),
}

pub fn outcome(disposition: UseDisposition) -> UseOutcome {
    UseOutcome {
        disposition,
        ..UseOutcome::rejected()
    }
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn use_map_harvest_object(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: &WorldObjectTarget,
    ) -> Result<Option<UseOutcome>, ()> {
        // An authored door has its own USE owner and cannot have a harvest receipt.
        if self.bundle_map().is_some_and(|map| {
            target
                .placement
                .strip_prefix(map.overlay.base().digest().as_slice())
                .and_then(|key| <[u8; 8]>::try_from(key).ok())
                .is_some_and(|key| map.facts.doors().contains(u64::from_be_bytes(key)))
        }) {
            return Ok(None);
        }
        let intent = UseIntent {
            target: UseTarget::WorldObject(target.clone()),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        };
        self.use_map_harvest(actor, command, &intent, Target::Object(target))
            .await
    }

    #[allow(clippy::result_unit_err)]
    pub async fn use_map_harvest_handle(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        // An unresolved handle can replay a harvest receipt. A definition hotkey cannot.
        if !matches!(intent.target, UseTarget::Item(_))
            || source.is_some_and(|source| {
                !matches!(source, ItemKey::MapBase { .. } | ItemKey::MapAdded(_))
            })
            || intent.use_with.is_some()
            || intent.use_with_map_item.is_some()
            || intent.use_with_position.is_some()
        {
            return Ok(None);
        }
        self.use_map_harvest(actor, command, intent, Target::Handle(source))
            .await
    }

    #[allow(clippy::result_unit_err)]
    pub async fn use_map_harvest(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        target: Target<'_>,
    ) -> Result<Option<UseOutcome>, ()> {
        let Some(fence) = command.item_fence else {
            return Ok(None);
        };
        let Some(map) = self.bundle_map() else {
            return Ok(None);
        };
        let Some(native) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        else {
            return Ok(None);
        };
        let mut request = MapHarvestRequest {
            command: CommandRef::new(
                command.game_session_id,
                CommandId::new(command.command_id).map_err(|_| ())?,
            ),
            intent: encode_item_use_intent(intent).map_err(|_| ())?,
            operand: None,
        };
        let retry = AdmissionRetryBudget::for_command(self.root);
        let weights = NativeItemWeights(native).with_suspended_imbuements(&self.0, None);
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(barrier) = HARVEST_INITIAL_READ_BARRIER.try_with(std::sync::Arc::clone) {
            barrier.wait().await;
            barrier.wait().await;
        }
        // Only an object that is or was harvestable can have a receipt.
        let harvestable = match &target {
            Target::Object(target) => target
                .placement
                .strip_prefix(map.overlay.base().digest().as_slice())
                .and_then(|key| <[u8; 8]>::try_from(key).ok())
                .is_none_or(|key| may_have_been_harvested(map, u64::from_be_bytes(key))),
            Target::Handle(Some(ItemKey::MapBase { placement_key, .. })) => {
                may_have_been_harvested(map, *placement_key)
            }
            Target::Handle(_) => true,
        };
        if !harvestable {
            return Ok(None);
        }
        let has_receipt = match self
            .root
            .map_harvest_receipt_exists(request.command, retry.deadline)
            .await
        {
            Ok(exists) => exists,
            Err(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&error);
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
        };
        if has_receipt {
            let permit = match self.host.spell_lane_permit().await {
                Ok(permit) => permit,
                Err(error) => {
                    oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&error);
                    return Ok(Some(outcome(UseDisposition::Rejected)));
                }
            };
            match retry
                .retry_command_guard(async || {
                    self.root
                        .harvest_map_item(
                            &permit,
                            self.character,
                            self.holder,
                            fence,
                            request.clone(),
                            native,
                            &weights,
                        )
                        .await
                })
                .await
            {
                Ok(Some(result)) => {
                    drop(permit);
                    self.settle_harvest_opening(actor, request.command, result.disposition)
                        .await;
                    if result.disposition == UseDisposition::Committed {
                        self.states.loop_ground.invalidate();
                        self.refresh_terrain_tools().await;
                    }
                    return Ok(Some(outcome(result.disposition)));
                }
                Ok(None) => (),
                Err(error) => {
                    oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&error);
                    return Ok(Some(outcome(UseDisposition::Rejected)));
                }
            }
        }
        let (operand, actor_position, opened_at) = {
            let (runtime, states) =
                oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(
                    &self.runtime,
                    &self.states.spell_states,
                )
                .await;
            let facts = map.facts.pinned();
            let source =
                oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapViewSource {
                    overlay: &map.overlay,
                    facts: &facts,
                    content_generation: runtime.content_pin().client_artifact_digest(),
                    reset_epoch: self.reset_epoch,
                };
            let (pos, key, before) = match target {
                Target::Object(target) => {
                    let selected =
                        match oteryn_gameplay_dispatch_core::gameplay_transport::world_map::resolve_map_target(&source, target, |_| {
                            None::<()>
                        }) {
                            Ok(value) => value,
                            Err(_) => return Ok(None),
                        };
                    let Ok(Some(tile)) = view::compose_tile(&map.overlay, &facts, selected.pos)
                    else {
                        return Ok(Some(UseOutcome::rejected()));
                    };
                    let Some(entry) = tile
                        .entries
                        .iter()
                        .find(|e| e.source.key() == MapEntryKey::Base(selected.placement_key))
                    else {
                        return Ok(None);
                    };
                    (selected.pos, selected.placement_key, entry.facts)
                }
                Target::Handle(Some(handle)) => {
                    match oteryn_gameplay_dispatch_core::gameplay_transport::world_map::resolve_map_handle(&source, handle) {
                        Ok(oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapHandleTarget::Base {
                            pos,
                            placement_key,
                            ..
                        }) => {
                            let Ok(Some(tile)) = view::compose_tile(&map.overlay, &facts, pos)
                            else {
                                return Ok(Some(UseOutcome::rejected()));
                            };
                            let Some(entry) = tile
                                .entries
                                .iter()
                                .find(|e| e.source.key() == MapEntryKey::Base(placement_key))
                            else {
                                return Ok(None);
                            };
                            (pos, placement_key, entry.facts)
                        }
                        Ok(oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapHandleTarget::Added { pos, id }) => {
                            // Only the boot owner's distinct stable namespace enters this path.
                            // Other movement, dropped and player-grown objects retain their USE owner.
                            let Some((appearance, x, y, z)) = fishing::world_change_item_source(id)
                            else {
                                return Ok(None);
                            };
                            if appearance != 13842
                                || (pos.x, pos.y, pos.floor) != (x, y, -(z as i8))
                            {
                                return Ok(Some(outcome(UseDisposition::Rejected)));
                            }
                            let Ok(Some(tile)) = view::compose_tile(&map.overlay, &facts, pos)
                            else {
                                return Ok(Some(UseOutcome::rejected()));
                            };
                            let Some(entry) = tile.entries.iter().find(|entry|
                                matches!(entry.source,view::EntrySource::Added(key) if key.get()==id)) else { return Ok(None); };
                            (pos, id, entry.facts)
                        }
                        _ => return Ok(None),
                    }
                }
                Target::Handle(None) => return Ok(None),
            };
            let plan = fishing::map_harvest(before.appearance_id, 1);
            let watch =
                oteryn_gameplay_dispatch_core::gameplay_transport::novelty_item_use::is_watch_id(
                    before.appearance_id,
                );
            if plan.is_none() && !watch {
                return Ok(None);
            }
            if !runtime
                .player_control_facts(actor, command.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
                || states.is_dead(actor)
                || pinned_index(&runtime, self.active_generation).is_none()
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            if !watch && !states.spell_idle(&runtime, actor, command.game_session_id) {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            if watch {
                // A static clock only publishes feedback. It has no harvest receipt.
                self.mark_use_receipt(command, None);
            }
            let Ok(actor_position) = runtime.read_actor_position(actor) else {
                return Ok(Some(UseOutcome::rejected()));
            };
            let actor_at = actor_position.position();
            if actor_at.floor != -i16::from(pos.floor)
                || actor_at.x.abs_diff(i32::from(pos.x)) > 1
                || actor_at.y.abs_diff(i32::from(pos.y)) > 1
            {
                return Ok(Some(outcome(UseDisposition::TooFar)));
            }
            if watch {
                return self
                    .host
                    .use_channel_watch(&runtime, actor, command, fence, intent);
            }
            let plan = plan.ok_or(())?;
            if facts.house_tile(pos) || before.bound || before.count != 1 || before.sub_type != 0 {
                return Ok(Some(outcome(UseDisposition::NothingToUse)));
            }
            let revision = facts.object_revision(key);
            if !map.facts.quest_callback_capacity(key, revision, 0) {
                return Ok(Some(outcome(UseDisposition::Exhausted)));
            }
            for appearance in std::iter::once(plan.after)
                .chain(plan.decay.and_then(|(id, _)| u16::try_from(id).ok()))
            {
                if map
                    .facts
                    .quest_callback_replacement(key, appearance)
                    .is_none()
                {
                    return Ok(Some(outcome(UseDisposition::NotPossible)));
                }
            }
            let mut placement = map.overlay.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            let (Ok(x), Ok(y), Some(floor), Ok(reset_epoch), Ok(expected_revision)) = (
                u16::try_from(actor_at.x),
                u16::try_from(actor_at.y),
                i8::try_from(actor_at.floor).ok().and_then(i8::checked_neg),
                i64::try_from(self.reset_epoch),
                i64::try_from(revision),
            ) else {
                return Ok(Some(UseOutcome::rejected()));
            };
            let actor_pos = TilePos { x, y, floor };
            let operand = MapHarvestOperand {
                scope: TerrainScope {
                    map_revision: crate::map::overlay::map_revision(map.overlay.base()),
                    content_generation: native.source_digest(),
                    reset_epoch,
                },
                mutation: MapMutation {
                    placement,
                    expected_revision,
                    before: u32::from(before.appearance_id),
                    after: u32::from(plan.after),
                    decay: plan.decay.into_iter().collect(),
                },
                actor_position: spatial(actor_pos),
                source_position: spatial(pos),
            };
            (operand, actor_position, pos)
        };
        let permit = match self.host.spell_lane_permit().await {
            Ok(permit) => permit,
            Err(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&error);
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
        };
        {
            let (runtime, states) =
                oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(
                    &self.runtime,
                    &self.states.spell_states,
                )
                .await;
            if runtime.read_actor_position(actor).ok() != Some(actor_position)
                || !runtime
                    .player_control_facts(actor, command.game_session_id)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                || !states.spell_idle(&runtime, actor, command.game_session_id)
                || states.is_dead(actor)
                || !self
                    .states
                    .player_trades
                    .physical(command.game_session_id, None)
            {
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
        }
        let reference = request.command;
        let opening = operand.opening(fence, native);
        request.operand = Some(operand);
        if !self.bind_use_receipt_owner(command, Some(UseReceipt::Harvest)) {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        // The commit may stand although its answer is lost, or although this command ends first.
        // Whoever then finds the receipt gives the user what the opening does, once.
        if let Some(opening) = opening {
            self.states
                .harvest_openings
                .owe(reference, (opened_at, opening));
        }
        let harvest = self.root.harvest_map_item(
            &permit,
            self.character,
            self.holder,
            fence,
            request,
            native,
            &weights,
        );
        #[cfg(any(test, feature = "test-support"))]
        let harvest = test_event_craft_writer(harvest);
        let result = match harvest.await {
            Ok(Some(result)) => result,
            Err(DurabilityError::CommitRejected | DurabilityError::CommitTransactionTimeout) => {
                self.states.harvest_openings.take(reference);
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
            Ok(None) => return Err(()),
            Err(error) => {
                // A refused checkout issued nothing; any other failure may have.
                let busy =
                    oteryn_gameplay_dispatch_core::gameplay_transport::checkout_outcome(&error)
                        .ok_or(())?;
                self.states.harvest_openings.take(reference);
                oteryn_gameplay_dispatch_core::gameplay_transport::park_command(busy);
                return Ok(Some(outcome(UseDisposition::Rejected)));
            }
        };
        drop(permit);
        if result.disposition == UseDisposition::Committed {
            self.states.loop_ground.invalidate();
            self.refresh_terrain_tools().await;
        }
        if let Some(text) = result.refusal {
            self.states
                .chat
                .push_quest_feedback(command.game_session_id, text);
        }
        self.settle_harvest_opening(actor, reference, result.disposition)
            .await;
        Ok(Some(outcome(result.disposition)))
    }
}

/// Whether a harvest receipt can name this base object: it is harvestable now, or something has
/// changed it since the map was loaded. An unknown object is answered with yes.
pub fn may_have_been_harvested(map: &crate::map::boot::BundleMap, key: u64) -> bool {
    use crate::map::view::MapFacts;
    if map.facts.object_revision(key) != 0 {
        return true;
    }
    let Some((pos, ordinal)) = view::placement_of(key) else {
        return true;
    };
    map.overlay
        .base()
        .tile(pos.x, pos.y, pos.floor)
        .and_then(|tile| {
            let (id, _) = tile
                .ids()
                .iter()
                .zip(tile.depths())
                .filter(|(_, depth)| **depth == 0)
                .nth(usize::from(ordinal))?;
            map.facts.base_entry(pos, ordinal, *id)
        })
        .is_none_or(|entry| {
            fishing::map_harvest(entry.appearance_id, 1).is_some()
                || oteryn_gameplay_dispatch_core::gameplay_transport::novelty_item_use::is_watch_id(
                    entry.appearance_id,
                )
        })
}

pub fn spatial(pos: TilePos) -> Vec<u8> {
    crate::durability::map_item_mint_audit::map_item_spatial_position(pos.x, pos.y, pos.floor)
}
