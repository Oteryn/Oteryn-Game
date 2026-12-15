//! CRAFT-1: existing bounded USE/use-with → current map station → atomic item owner.
use super::connection::{FreshAdmissionAuthority, UseCommand, UseOutcome};
use super::item_ref_admission::{NativeItemWeights, pinned_index};
use super::item_view::{ItemKey, SessionItemView};
use super::{AdmissionRefusal, AdmissionRetryBudget, ComposedFreshAdmission};
use crate::durability::item_craft::{
    CRUSHER_KEY, GroundSculpture, ItemCraftRequest, SculptureGroundTarget,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_use::{ItemUseError, ItemUseInventory};
use crate::durability::{CheckoutOutcome, CheckoutResult, DurabilityError, HolderBusy};
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::map::view::{self, MapEntryKey, MapFacts};
use oteryn_gameplay_items::item_craft::carried_cooking_conversion;
use oteryn_gameplay_progression::hit_training::{FISHING_TRIES_PER_USE, SkillFamily};
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
use oteryn_protocol_oteryn::world_map::MapDefinition;
use oteryn_protocol_oteryn::world_object::{MapUseTarget, UseDisposition, UseIntent, UseTarget};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
struct CraftAttempt {
    busy: Option<HolderBusy>,
    fishing_try: Option<Arc<FishingTry>>,
}

pub(super) struct FishingTry {
    at: u64,
    credited: AtomicBool,
}

enum CraftInventoryError {
    Busy,
    Failed,
}

impl CraftInventoryError {
    fn use_outcome(self) -> Option<UseOutcome> {
        match self {
            Self::Busy => None,
            Self::Failed => Some(UseOutcome::rejected()),
        }
    }
}

impl CraftAttempt {
    fn inventory(
        &mut self,
        result: CheckoutResult<ItemUseInventory, ItemUseError>,
    ) -> Result<ItemUseInventory, CraftInventoryError> {
        match result.checkout_outcome() {
            CheckoutOutcome::Acquired(inventory) => Ok(inventory),
            CheckoutOutcome::Busy(busy) => {
                self.busy = Some(busy);
                Err(CraftInventoryError::Busy)
            }
            CheckoutOutcome::Failed(error) => {
                crate::gameplay_transport::operator_event(&format!(
                    "event=holder_checkout_failed error={error:?}"
                ));
                Err(CraftInventoryError::Failed)
            }
        }
    }
}

mod dispenser;
#[cfg(test)]
pub(in crate::gameplay_transport) use dispenser::{
    DISPENSER_ACK_BARRIER, DISPENSER_COLLISION_BARRIER,
};
pub(super) mod enchanting;
mod harvest;
mod planting;
pub(super) mod rope;
mod skinning;
#[cfg(test)]
pub(super) use skinning::FAIL_SKINNING_PROJECTION;
pub(super) mod terrain;
mod thornfire;

#[cfg(test)]
tokio::task_local! {
    pub(super) static HARVEST_OPERAND_BARRIER: std::sync::Arc<tokio::sync::Barrier>;
    pub(super) static HARVEST_INITIAL_READ_BARRIER: std::sync::Arc<tokio::sync::Barrier>;
    pub(super) static CRAFT_RECEIPT_BARRIER: std::cell::RefCell<Option<std::sync::Arc<tokio::sync::Barrier>>>;
    pub(super) static FISHING_CHECKOUT_BARRIER: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
    pub(super) static FISHING_CREDIT_ATTEMPTS: std::cell::Cell<u32>;
}

pub(super) async fn dispatch<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    command: UseCommand,
    intent: UseIntent,
    view: Option<&SessionItemView>,
) -> Option<UseOutcome> {
    let source = match intent.target {
        UseTarget::Item(handle) => view.and_then(|v| v.resolve(handle)),
        _ => None,
    };
    let target = match &intent.use_with_map_item {
        Some(MapUseTarget::Item(handle)) => view.and_then(|v| v.resolve(*handle)),
        _ => None,
    };
    authority
        .use_craft(actor, command, intent, source, target)
        .await
}

pub(super) async fn retry_item_use_holder<T>(
    retry: &AdmissionRetryBudget<'_>,
    mut step: impl AsyncFnMut() -> Result<T, ItemUseError>,
) -> Result<T, ItemUseError> {
    retry_busy(retry, async || match step().await {
        Err(ItemUseError::Unavailable(error)) => Err(error),
        result => Ok(result),
    })
    .await
    .unwrap_or_else(|error| Err(ItemUseError::Unavailable(error)))
}

// These calls acquire the holder before issuing the transaction. Only retry an
// unavailable checkout here: a deadline on a live pass may interrupt COMMIT.
async fn retry_busy<T>(
    retry: &AdmissionRetryBudget<'_>,
    mut operation: impl AsyncFnMut() -> Result<T, DurabilityError>,
) -> Result<T, DurabilityError> {
    loop {
        let result = operation().await;
        if !result
            .as_ref()
            .is_err_and(|error| super::checkout_outcome(error).is_some())
            || !retry
                .retries_unavailable(AdmissionRefusal::Unavailable)
                .await
        {
            return result;
        }
    }
}

fn write_disposition(
    result: Result<Option<UseDisposition>, DurabilityError>,
) -> Result<UseDisposition, ()> {
    match result {
        Ok(Some(disposition)) => Ok(disposition),
        Err(
            DurabilityError::Database(_)
            | DurabilityError::CommitOutcomeUnknown
            | DurabilityError::RootPassDeadlineExceeded,
        ) => {
            // A database failure during the mutation is not a gameplay refusal.
            // Keep the USE reserved for receipt reconciliation.
            Err(())
        }
        Ok(None) | Err(_) => Ok(UseDisposition::Rejected),
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static STALL_EVENT_CRAFT_COMMIT: std::cell::Cell<bool>;
}

#[cfg(test)]
pub(super) async fn test_event_craft_writer<F: std::future::Future>(writer: F) -> F::Output {
    if STALL_EVENT_CRAFT_COMMIT.try_with(|_| ()).is_err() {
        return writer.await;
    }
    let (result, reached) = crate::durability::with_stalled_commit_response(writer).await;
    let _ = STALL_EVENT_CRAFT_COMMIT.try_with(|withheld| withheld.set(reached));
    result
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_cooking_conversion(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Option<UseOutcome> {
        if matches!(
            intent.use_with_map_item.as_ref(),
            Some(MapUseTarget::Item(_))
        ) {
            match self
                .use_carried_quest_item_targeted(actor, command, &intent, source, target)
                .await
            {
                Ok(Some(outcome)) => return Some(outcome),
                Ok(None) => {}
                Err(()) => return None,
            }
        }
        match self
            .use_carried_quest_recipe(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        if let Some(outcome) = self
            .use_shared_callback_handle(actor, command, source, target)
            .await
        {
            return Some(outcome);
        }
        match self
            .use_dispenser(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        match self
            .use_skinning(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        match self
            .use_planting(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        self.mark_use_receipt(command, Some(super::session_ingress::UseReceipt::Craft));
        if let Some(result) = self
            .use_enchanting(actor, command, &intent, source, target)
            .await
        {
            return result;
        }
        self.mark_use_receipt(command, None);
        match self
            .use_soulpit_obelisk(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        match self
            .use_soul_core(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        self.mark_use_receipt(command, None);
        match self
            .use_rope_tool(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(rope::RopeUseError::Preflight) => return Some(UseOutcome::rejected()),
            // Still busy after the bounded holder FIFO wait; nothing was committed.
            Err(rope::RopeUseError::HolderBusy(busy)) => {
                super::park_command(busy);
                return None;
            }
            Err(rope::RopeUseError::OutcomeUnknown) => return None,
        }
        match self
            .use_terrain_tool(actor, command, &intent, source, target)
            .await
        {
            Ok(Some(outcome)) => return Some(outcome),
            Ok(None) => {}
            Err(()) => return None,
        }
        let budget = AdmissionRetryBudget::for_command(self.root);
        loop {
            let mut attempt = CraftAttempt::default();
            let outcome = self
                .use_cooking_conversion_once(actor, command, &intent, source, target, &mut attempt)
                .await;
            if attempt.busy.is_none()
                || outcome
                    .as_ref()
                    .is_some_and(|result| result.disposition == UseDisposition::Committed)
            {
                if outcome.is_some()
                    && let Some(attempt) = attempt.fishing_try
                {
                    self.credit_fishing_try(actor, command.game_session_id, &attempt)
                        .await;
                }
                return outcome;
            }
            if !budget
                .retries_unavailable(AdmissionRefusal::Unavailable)
                .await
            {
                if let Some(busy) = attempt.busy {
                    super::park_command(busy);
                }
                return None;
            }
        }
    }

    pub(super) async fn credit_fishing_try(
        &self,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
        attempt: &FishingTry,
    ) {
        let Some(native) = self
            .active_generation
            .and_then(|generation| generation.native_gameplay())
        else {
            return;
        };
        let mut due = Vec::new();
        {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            if attempt.credited.swap(true, Ordering::Relaxed) {
                return;
            }
            #[cfg(test)]
            let _ = FISHING_CREDIT_ATTEMPTS.try_with(|count| count.set(count.get() + 1));
            super::attack::skill_training::train_hit(
                &mut states,
                &runtime,
                native.training_formula(),
                actor,
                session,
                SkillFamily::Fishing,
                attempt.at.max(self.owner_now().get()),
                |_| FISHING_TRIES_PER_USE,
                &mut due,
            );
        }
        self.save_trained_levels(due).await;
    }

    async fn use_cooking_conversion_once(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
        attempt: &mut CraftAttempt,
    ) -> Option<UseOutcome> {
        let disposition = |d| {
            Some(UseOutcome {
                disposition: d,
                ..UseOutcome::rejected()
            })
        };
        let (Some(fence), Ok(id), Some(native)) = (
            command.item_fence,
            CommandId::new(command.command_id),
            self.active_generation
                .and_then(crate::content::ActiveGeneration::native_gameplay),
        ) else {
            return disposition(UseDisposition::Rejected);
        };
        self.mark_use_receipt(command, Some(super::session_ingress::UseReceipt::Craft));
        let permit = match self.try_spell_lane_permit().await.checkout_outcome() {
            super::CheckoutOutcome::Acquired(permit) => permit,
            super::CheckoutOutcome::Busy(busy) => {
                attempt.busy = Some(busy);
                return None;
            }
            super::CheckoutOutcome::Failed(error) => {
                crate::gameplay_transport::report_checkout_failure(&error);
                return disposition(UseDisposition::Rejected);
            }
        };
        let Ok(encoded) = oteryn_protocol_oteryn::world_object::encode_item_use_intent(intent)
        else {
            return disposition(UseDisposition::Rejected);
        };
        let retry = AdmissionRetryBudget::for_command(self.root);
        let weights = NativeItemWeights(native).for_admission(self);
        let mut request = ItemCraftRequest {
            command: CommandRef::new(command.game_session_id, id),
            source: [0; 16],
            tool: None,
            ingredient: None,
            gathering: None,
            enchanting: None,
            station: None,
            intent: encoded,
        };
        // Replay precedes current handles and custody, including input retirement and reconnect.
        #[cfg(test)]
        if let Ok(Some(barrier)) =
            CRAFT_RECEIPT_BARRIER.try_with(|barrier| barrier.borrow_mut().take())
        {
            barrier.wait().await;
            barrier.wait().await;
        }
        match retry
            .retry_command_guard(async || {
                self.root
                    .craft_item(
                        &permit,
                        self.character,
                        self.holder,
                        fence,
                        request.clone(),
                        native,
                        &weights,
                        true,
                    )
                    .await
            })
            .await
        {
            Ok(Some(result)) => {
                if result == UseDisposition::Committed {
                    self.states.loop_ground.invalidate();
                    if intent.use_with_map_item.is_some() {
                        // The craft is committed; a failed wolf projection must not drop its reply.
                        let _ = self
                            .project_thornfire_release(
                                command,
                                request.command,
                                &request.intent,
                                &permit,
                            )
                            .await;
                        drop(permit);
                        self.refresh_terrain_tools().await;
                    }
                }
                return disposition(result);
            }
            Ok(None) => {}
            // Return holder contention to the outer retry after releasing this lane.
            Err(error) => {
                attempt.busy = error.holder_busy();
                if attempt.busy.is_none() {
                    super::command_write::record_prewrite_read_error(&error);
                    return disposition(UseDisposition::Rejected);
                }
                return None;
            }
        }
        let source = match (source, &intent.target) {
            (Some(ItemKey::Instance(source)), _) => Some(source),
            (_, UseTarget::ItemByDefinition(wanted)) if intent.use_with_map_item.is_some() => {
                let index = native.item_index()?;
                let (key, revision) = index.definition_at(*wanted)?;
                if !matches!(key, "oteryn:item.tibia.i12722" | "oteryn:item.tibia.i12819") {
                    return disposition(UseDisposition::StaleState);
                }
                let inventory = match retry_item_use_holder(&retry, async || {
                    self.root
                        .read_item_use_inventory(self.character, self.holder, fence)
                        .await
                })
                .await
                {
                    Ok(inventory) => inventory,
                    Err(ItemUseError::Unavailable(error)) => {
                        attempt.busy = super::checkout_outcome(&error);
                        if attempt.busy.is_none() {
                            return disposition(UseDisposition::Rejected);
                        }
                        return None;
                    }
                    Err(_) => return None,
                };
                inventory
                    .first_unreserved(
                        &TypedDefinitionRef {
                            family: "Item".into(),
                            production_key: key.into(),
                            revision_ref: revision.into(),
                        },
                        &[],
                    )
                    .ok()
            }
            _ => None,
        };
        let Some(source) = source else {
            return disposition(UseDisposition::StaleState);
        };
        request.source = source;
        let mut sculpture_ground = None;
        let mut consecration_feedback = None;
        // Crystal 201189f8 data-global/scripts/actions/other/baking.lua:8-37,49-51 uses a
        // second carried ingredient for dough, chocolate/garlic dough, trays and sugar oat.
        // Resolve its exact current definition here; the durable owner locks and consumes it.
        if let Some(ItemKey::Instance(ingredient)) = target {
            // I11's carried second-ingredient branch is an action in Crystal's baking handler;
            // unlike the other craft owners above, it must not run while dead or casting.
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if !carried_ingredient_action_allowed(
                states.is_dead(actor),
                states.spell_idle(&runtime, actor, command.game_session_id),
            ) {
                return disposition(UseDisposition::Rejected);
            }
            drop(states);
            drop(runtime);
            let inventory = match attempt.inventory(
                self.root
                    .checkout_item_use_inventory(self.character, self.holder, fence)
                    .await,
            ) {
                Ok(inventory) => inventory,
                Err(error) => return error.use_outcome(),
            };
            let mut carried = inventory
                .backpack
                .iter()
                .flat_map(|bag| &bag.entries)
                .chain(inventory.nested.iter().map(|(_, entry)| entry));
            let entry = carried
                .clone()
                .find(|entry| entry.item.item_instance_id == ingredient);
            let used = carried.find(|entry| entry.item.item_instance_id == source);
            let crusher = used.filter(|entry| entry.item.definition.production_key == CRUSHER_KEY);
            if let Some(crusher) = crusher {
                if !matches!(intent.use_with_map_item, Some(MapUseTarget::Item(_)))
                    || intent.use_with.is_some()
                    || intent.use_with_position.is_some()
                {
                    return disposition(UseDisposition::NothingToUse);
                }
                if entry.is_none() {
                    return disposition(UseDisposition::StaleState);
                }
                request.source = ingredient;
                request.tool = Some(source);
                request.station = Some(crusher.item.definition.clone());
            } else if let Some(entry) = entry {
                let retained_tool = used.filter(|tool| {
                    oteryn_gameplay_items::item_craft::carried_tool_conversion(
                        native,
                        &tool.item.definition,
                        &entry.item.definition,
                    )
                    .is_some()
                });
                if let Some(tool) = retained_tool {
                    request.source = ingredient;
                    request.tool = Some(source);
                    request.station = Some(tool.item.definition.clone());
                } else {
                    consecration_feedback = used.and_then(|used| {
                        sacred_antler_feedback(
                            native,
                            &used.item.definition,
                            &entry.item.definition,
                        )
                    });
                    request.ingredient = Some(ingredient);
                    request.station = Some(entry.item.definition.clone());
                }
            } else {
                let Some(placement) = sculpture_tile(self, actor).await else {
                    return disposition(UseDisposition::Rejected);
                };
                let (Some(index), Some(map)) = (native.item_index(), self.bundle_map()) else {
                    return disposition(UseDisposition::Rejected);
                };
                let ground = match super::loop_move::loop_ground_in_lane(
                    self,
                    &permit,
                    map.overlay.base(),
                    index,
                )
                .await
                {
                    Ok(ground) => ground,
                    Err(super::loop_move::LaneGroundError::HolderBusy(busy)) => {
                        attempt.busy = Some(busy);
                        return None;
                    }
                    Err(super::loop_move::LaneGroundError::Unavailable) => {
                        return disposition(UseDisposition::Rejected);
                    }
                };
                let Some((pos, _)) = ground.ground_entry(&ingredient) else {
                    return disposition(UseDisposition::Rejected);
                };
                let facts = map.facts.pinned();
                let facts = ground.facts(&facts);
                let tile = view::compose_tile(ground.overlay(), &facts, pos).ok()??;
                let entry = tile
                    .entries
                    .iter()
                    .find(|entry| entry.source.key() == MapEntryKey::Ground(ingredient))?;
                let MapDefinition::Item(reference) = entry.facts.definition else {
                    return None;
                };
                let definition = super::item_look::typed_definition(index, reference)?;
                let tool = inventory
                    .backpack
                    .iter()
                    .flat_map(|b| &b.entries)
                    .chain(inventory.nested.iter().map(|(_, entry)| entry))
                    .find(|entry| entry.item.item_instance_id == source)?;
                if !item_id(&tool.item.definition.production_key)
                    .zip(item_id(&definition.production_key))
                    .is_some_and(|(tool, target)| {
                        oteryn_gameplay_items::fishing::is_sculpture(tool, target)
                    })
                {
                    return disposition(UseDisposition::NothingToUse);
                }
                let actor_cell = crate::durability::spell_items_abi::decode_ground_cell(
                    &placement.spatial_position,
                )
                .ok()?;
                if actor_cell.z != i32::from(pos.floor)
                    || actor_cell.x.abs_diff(i32::from(pos.x)) > 1
                    || actor_cell.y.abs_diff(i32::from(pos.y)) > 1
                {
                    return disposition(UseDisposition::TooFar);
                }
                if entry.facts.bound
                    || facts.house_tile(pos)
                    || entry.facts.count != 1
                    || entry.facts.sub_type != 0
                {
                    return disposition(UseDisposition::NothingToUse);
                }
                sculpture_ground = Some(GroundSculpture {
                    actor: placement,
                    target: Some(SculptureGroundTarget {
                        position: ground.pickup_cell(&ingredient)?,
                        ordinal: ground.ground_ordinal(&ingredient)?,
                    }),
                });
                request.ingredient = Some(ingredient);
                request.station = Some(definition);
            }
        }
        let (station, map_target) = {
            if let Some(station) = request.station.clone() {
                (station, None)
            } else {
                let mut runtime = self.runtime.lock().await;
                let (Some(index), Some(at)) = (
                    pinned_index(&runtime, self.active_generation),
                    super::bundle_map_position(&mut runtime, self.movement_cells(), actor),
                ) else {
                    return disposition(UseDisposition::Rejected);
                };
                let facts = at.map.facts.pinned();
                let map = super::world_map::MapViewSource {
                    overlay: &at.map.overlay,
                    facts: &facts,
                    content_generation: at.content_generation,
                    reset_epoch: self.reset_epoch,
                };
                let resolved = match &intent.use_with_map_item {
                    Some(MapUseTarget::Object(object)) => {
                        super::world_map::resolve_map_target(&map, object, |_| None::<()>)
                            .ok()
                            .map(|t| (t.pos, MapEntryKey::Base(t.placement_key)))
                    }
                    Some(MapUseTarget::Item(_)) => target
                        .and_then(|key| super::world_map::resolve_map_handle(&map, key).ok())
                        .and_then(|t| match t {
                            super::world_map::MapHandleTarget::Base {
                                pos, placement_key, ..
                            } => Some((pos, MapEntryKey::Base(placement_key))),
                            _ => None,
                        }),
                    None => None,
                };
                let Some((pos, key)) = resolved else {
                    return disposition(UseDisposition::StaleState);
                };
                if i16::from(pos.floor) != at.at.floor
                    || at.at.x.abs_diff(i32::from(pos.x)) > 1
                    || at.at.y.abs_diff(i32::from(pos.y)) > 1
                {
                    return disposition(UseDisposition::TooFar);
                }
                let Ok(Some(tile)) = view::compose_tile(&at.map.overlay, &facts, pos) else {
                    return disposition(UseDisposition::Rejected);
                };
                let Some(entry) = tile.entries.iter().find(|e| e.source.key() == key) else {
                    return disposition(UseDisposition::Rejected);
                };
                let map_target = (
                    key,
                    facts.object_revision(match key {
                        MapEntryKey::Base(k) => k,
                        _ => return disposition(UseDisposition::Rejected),
                    }),
                    entry.facts.bound
                        || facts.house_tile(pos)
                        || entry.facts.count != 1
                        || entry.facts.sub_type != 0,
                    pos,
                );
                let definition = match entry.facts.definition {
                    MapDefinition::Item(reference) => {
                        super::item_look::typed_definition(index, reference)?
                    }
                    MapDefinition::Terrain(_)
                        if entry.facts.appearance_id
                            == oteryn_gameplay_world_change::phase::BOG =>
                    {
                        TypedDefinitionRef {
                            family: "Terrain".into(),
                            production_key: "oteryn:item.tibia.i12721".into(),
                            revision_ref: "definition-r1".into(),
                        }
                    }
                    _ => return disposition(UseDisposition::NothingToUse),
                };
                (definition, Some(map_target))
            }
        };
        request.station = Some(station);
        use oteryn_gameplay_world_change::contribution::{CORPSE, LakeState};
        let in_lake = map_target.is_some_and(|(_, _, invalid, pos)| {
            !invalid && LakeState::contains(pos.x, pos.y, pos.floor)
        });
        let lake_target = request
            .station
            .as_ref()
            .and_then(|s| item_id(&s.production_key));
        let dirty_water = lake_target.is_some_and(|id| (12558..=12563).contains(&id));
        let spent_water = lake_target.is_some_and(|id| (12558..=12560).contains(&id));
        let mut deposit = false;
        let mut catch_roll = 1;
        let mut fishing_skill = 10;
        // Fishing is the same durable consume/mint owner as cooking, but keeps the rod and
        // consumes a worm only after the skill-scaled catch succeeds.
        if let Some((_, _, _, target_pos)) = map_target
            && (dirty_water
                || request
                    .station
                    .as_ref()
                    .is_some_and(|s| oteryn_gameplay_items::fishing::is_water(&s.production_key)))
        {
            let inventory = match attempt.inventory(
                self.root
                    .checkout_item_use_inventory(self.character, self.holder, fence)
                    .await,
            ) {
                Ok(inventory) => inventory,
                Err(error) => return error.use_outcome(),
            };
            let entries = inventory
                .backpack
                .iter()
                .flat_map(|b| &b.entries)
                .chain(inventory.nested.iter().map(|(_, entry)| entry));
            deposit = in_lake
                && (dirty_water || lake_target == Some(LakeState::Clean.water()))
                && entries.clone().any(|entry| {
                    entry.item.item_instance_id == source
                        && entry.item.definition.production_key == CORPSE
                });
            if !deposit {
                if (dirty_water && !in_lake)
                    || spent_water
                    || (in_lake && lake_target == Some(LakeState::Clean.water()))
                {
                    return disposition(UseDisposition::NothingToUse);
                }
                let water_key = &request.station.as_ref()?.production_key;
                let target_id = item_id(water_key)?;
                let mechanical_sewer = oteryn_gameplay_items::fishing::is_yalahar_sewer_water(
                    target_id,
                    target_pos.x,
                    target_pos.y,
                    target_pos.floor,
                );
                let rod = entries.clone().find(|entry| {
                    entry.item.item_instance_id == source
                        && oteryn_gameplay_items::fishing::accepts_fishing_rod(
                            &entry.item.definition.production_key,
                            water_key,
                        )
                        || (entry.item.item_instance_id == source
                            && mechanical_sewer
                            && entry.item.definition.production_key == "oteryn:item.tibia.i9306")
                });
                let Some(rod) = rod else {
                    return disposition(UseDisposition::NothingToUse);
                };
                let use_sewer_nail = mechanical_sewer
                    && rod.item.definition.production_key == "oteryn:item.tibia.i9306";
                let rod = rod.item.item_instance_id;
                let bait = if use_sewer_nail {
                    oteryn_gameplay_items::fishing::NAIL
                } else {
                    oteryn_gameplay_items::fishing::WORM
                };
                let fish_refusal = |reason| {
                    Some(UseOutcome {
                        disposition: UseDisposition::NothingToUse,
                        refusal_detail: Some(reason),
                        ..UseOutcome::rejected()
                    })
                };
                let Some(consumable) = entries
                    .clone()
                    .find(|entry| entry.item.definition.production_key == bait)
                    .map(|entry| entry.item.item_instance_id)
                else {
                    return fish_refusal(RefusalDetail::FishingMissingBait);
                };
                let now =
                    u64::try_from(self.clock_origin.elapsed().as_micros()).unwrap_or(u64::MAX);
                let skill = {
                    let runtime = self.runtime.lock().await;
                    let states = self.states.spell_states.lock().await;
                    states
                        .get(&runtime, actor, command.game_session_id)
                        .and_then(|state| state.live_skill(SkillFamily::Fishing.index(), now))
                        .and_then(|value| u16::try_from(value).ok())
                        .unwrap_or(10)
                };
                let rolls = fishing_rolls(
                    native.source_digest(),
                    command.game_session_id,
                    command.command_id,
                    &request.intent,
                )?;
                let roll = rolls.catch;
                catch_roll = roll;
                fishing_skill = skill;
                attempt.fishing_try = Some(Arc::new(FishingTry {
                    at: now,
                    credited: AtomicBool::new(false),
                }));
                let caught = oteryn_gameplay_items::fishing::catches(skill, roll);
                if use_sewer_nail {
                    use crate::durability::character_death::PlayerDeathOccurrence;
                    use oteryn_gameplay_items::fishing::{
                        MechanicalSewerAttempt, mechanical_sewer_attempt,
                    };
                    let shocked =
                        mechanical_sewer_attempt(target_id, true, true, caught, rolls.shock)
                            == MechanicalSewerAttempt::Shocked;
                    let runtime = self.runtime.lock().await;
                    let mut states = self.states.spell_states.lock().await;
                    if runtime.owner_fence().is_err() {
                        return disposition(UseDisposition::StaleState);
                    }
                    if shocked
                        && (!self
                            .states
                            .player_trades
                            .physical(command.game_session_id, Some(source))
                            || states.is_dead(actor)
                            || !states.spell_idle(&runtime, actor, command.game_session_id))
                    {
                        return disposition(UseDisposition::Rejected);
                    }
                    let map = self.bundle_map()?;
                    let (MapEntryKey::Base(placement), revision, _, _) = map_target? else {
                        return disposition(UseDisposition::StaleState);
                    };
                    if map.facts.pinned().object_revision(placement) != revision {
                        return disposition(UseDisposition::StaleState);
                    }

                    map.facts.emit_movement_effect(target_pos, 2);
                    if shocked {
                        let session = command.game_session_id;
                        let Some(current) = states.get(&runtime, actor, session) else {
                            return disposition(UseDisposition::StaleState);
                        };
                        let (mut next, hit) =
                            crate::spell::actor_conditions::stage_item_health_loss(
                                current, 35, now,
                            )
                            .ok()?;
                        let death = if hit.health_after == 0 {
                            states.deaths.try_reserve(1).ok()?;
                            let occurrence = PlayerDeathOccurrence::from_bytes(
                                super::SecureIdentifiers.source_think_event_id()?,
                            )
                            .ok()?;
                            Some(super::actor_spell::PlayerDeath {
                                occurrence,
                                public_cause: None,
                                cell: runtime.read_actor_position(actor).ok()?.position(),
                            })
                        } else {
                            let _ = stage_sewer_shock_outfit(&mut next, native, now, &rolls);
                            next.source_set_batch_revision(current.revision().checked_add(1)?);
                            None
                        };
                        if !states.commit(&runtime, actor, session, next) {
                            return disposition(UseDisposition::StaleState);
                        }
                        if let Some(death) = death {
                            states.deaths.push((actor, session, death));
                        }
                        map.facts.emit_movement_effect(target_pos, 12); // CONST_ME_ENERGYHIT
                        self.states.chat.publish_quest_speech(
                            &runtime,
                            actor,
                            session,
                            "Yikes! That DID hurt!",
                        );
                        states.owner_wake.notify_one();

                        return disposition(UseDisposition::Committed);
                    }
                }
                if !caught {
                    return fish_refusal(RefusalDetail::FishingNoCatch);
                }
                request.tool = Some(rod);
                request.source = consumable;
                #[cfg(test)]
                if let Ok(barrier) = FISHING_CHECKOUT_BARRIER.try_with(std::sync::Arc::clone) {
                    barrier.0.notify_one();
                    barrier.1.notified().await;
                }
            }
        }
        let inventory = match attempt.inventory(
            self.root
                .checkout_item_use_inventory(self.character, self.holder, fence)
                .await,
        ) {
            Ok(inventory) => inventory,
            Err(error) => return error.use_outcome(),
        };
        let tool = inventory
            .backpack
            .iter()
            .flat_map(|b| &b.entries)
            .chain(inventory.nested.iter().map(|(_, entry)| entry))
            .find(|entry| entry.item.item_instance_id == source);
        let target_id = request
            .station
            .as_ref()
            .and_then(|s| item_id(&s.production_key));
        let tool_id = tool.and_then(|entry| item_id(&entry.item.definition.production_key));
        if let Some((MapEntryKey::Base(key), revision, invalid, position)) = map_target
            && let (Some(tool), Some(tool_id), Some(target_id)) = (tool, tool_id, target_id)
            && let Some(attempt) = deposit
                .then_some(oteryn_gameplay_items::fishing::GatheringAttempt {
                    after: None,
                    yield_item: None,
                    consumes_bait: true,
                })
                .or_else(|| thornfire::attempt(position, tool_id, target_id))
                .or_else(|| {
                    oteryn_gameplay_items::event_planting::planting_attempt(tool_id, target_id)
                })
                .or_else(|| {
                    oteryn_gameplay_items::fishing::gathering_attempt(
                        tool_id,
                        target_id,
                        fishing_skill,
                        catch_roll,
                        gathering_roll(
                            native.source_digest(),
                            command.game_session_id,
                            command.command_id,
                            &request.intent,
                        )?,
                    )
                })
        {
            let seed_attempt =
                oteryn_gameplay_items::event_planting::planting_attempt(tool_id, target_id);
            if invalid {
                return disposition(UseDisposition::NothingToUse);
            }
            let map = self.bundle_map()?;
            if map.facts.terrain_tool_action(key) != Some(None)
                || !map.facts.quest_callback_capacity(key, revision, 0)
            {
                return disposition(UseDisposition::NothingToUse);
            }
            if seed_attempt.is_some() {
                let after = attempt.after?;
                let appearances = std::iter::once(u32::from(after)).chain(
                    oteryn_gameplay_items::event_planting::planting_decays(after)
                        .into_iter()
                        .map(|(state, _)| state),
                );
                for appearance in appearances {
                    let appearance = u16::try_from(appearance).ok()?;
                    if map
                        .facts
                        .quest_callback_replacement(key, appearance)
                        .is_none()
                    {
                        return disposition(UseDisposition::NotPossible);
                    }
                }
            }
            let mut placement = map.overlay.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            request.gathering = Some(crate::durability::item_craft::GatheringCraft {
                scope: crate::durability::terrain_tool::TerrainScope {
                    map_revision: crate::map::overlay::map_revision(map.overlay.base()),
                    content_generation: native.source_digest(),
                    reset_epoch: i64::try_from(self.reset_epoch).ok()?,
                },
                mutation: crate::durability::terrain_tool::TerrainMutation {
                    quest_catalogue: None,
                    tool: source,
                    tool_key: tool.item.definition.production_key.clone(),
                    tool_revision: tool.item.definition.revision_ref.clone(),
                    placement,
                    expected_revision: i64::try_from(revision).ok()?,
                    before: u32::from(target_id),
                    after: attempt.after.map_or(0, u32::from),
                    // Crystal items.xml:18875-18881: only spent hole 7237 decays;
                    // the open 7236 made by a pick has no duration/decayTo.
                    decay: if attempt.after == Some(7237) {
                        vec![(7200, 900_000)]
                    } else if tool_id == 9306 && attempt.after == Some(4609) {
                        // Crystal items.xml:13998-14005: spent sewer water recovers in 20 min.
                        vec![(4597, 1_200_000)]
                    } else if attempt
                        .after
                        .is_some_and(|id| (12558..=12560).contains(&id))
                    {
                        vec![(u32::from(target_id), 1_200_000)]
                    } else if seed_attempt.is_some() {
                        oteryn_gameplay_items::event_planting::planting_decays(attempt.after?)
                    } else {
                        Vec::new()
                    },
                },
                attempt,
            });
        }
        let terrain_marble_yield = request
            .gathering
            .as_ref()
            .is_some_and(|g| g.mutation.before == 10426 && g.attempt.yield_item.is_some());
        let carried_marble_yield = sculpture_ground.is_none()
            && request.ingredient.is_some()
            && target_id == Some(10426)
            && tool_id.is_some_and(|tool| {
                gathering_roll(
                    native.source_digest(),
                    command.game_session_id,
                    command.command_id,
                    &request.intent,
                )
                .and_then(|roll| {
                    oteryn_gameplay_items::fishing::gathering_attempt(tool, 10426, 10, 1, roll)
                })
                .is_some_and(|attempt| attempt.yield_item.is_some())
            });
        if terrain_marble_yield || carried_marble_yield {
            let placement = sculpture_tile(self, actor).await;
            if terrain_marble_yield && placement.is_none() {
                return None;
            }
            sculpture_ground = placement.map(|actor| GroundSculpture {
                actor,
                target: None,
            });
        }
        if !self.states.player_trades.physical_items(
            command.game_session_id,
            [
                Some(source),
                request.ingredient,
                request.tool,
                Some(request.source),
            ],
        ) {
            return disposition(UseDisposition::Rejected);
        }
        // Invalidate even when the write's reply is lost or the task is
        // cancelled. The next projection waits for the physical owner.
        let ground_change = sculpture_ground
            .as_ref()
            .map(|_| self.states.loop_ground.sculpture_change());
        if let Some(attempt) = &attempt.fishing_try
            && !self.bind_use_receipt_owner(
                command,
                Some(super::session_ingress::UseReceipt::Fishing(Arc::clone(
                    attempt,
                ))),
            )
        {
            return disposition(UseDisposition::Rejected);
        }
        let write = retry_busy(&retry, async || {
            if let Some(ground) = sculpture_ground.clone() {
                self.root
                    .craft_item_on_ground(
                        &permit,
                        self.character,
                        self.holder,
                        fence,
                        request.clone(),
                        native,
                        &weights,
                        ground,
                    )
                    .await
            } else {
                self.root
                    .craft_item(
                        &permit,
                        self.character,
                        self.holder,
                        fence,
                        request.clone(),
                        native,
                        &weights,
                        false,
                    )
                    .await
            }
        });
        #[cfg(test)]
        let write = test_event_craft_writer(write);
        let result = write.await;
        if let Err(error) = &result
            && super::checkout_outcome(error).is_some()
        {
            attempt.busy = error.holder_busy().or(attempt.busy);
            return None;
        }
        let result = write_disposition(result).ok()?;
        drop(ground_change);
        if result == UseDisposition::Committed
            && request
                .gathering
                .as_ref()
                .is_some_and(|g| g.mutation.tool_key == "oteryn:item.tibia.i12722")
        {
            // The craft is committed; a failed wolf projection must not drop its reply.
            let _ = self
                .project_thornfire_release(command, request.command, &request.intent, &permit)
                .await;
        }
        drop(permit);
        if result == UseDisposition::Committed {
            if let Some((line, effect)) = consecration_feedback {
                self.states
                    .chat
                    .push_quest_feedback(command.game_session_id, line);
                let runtime = self.runtime.lock().await;
                if let Some(map) = self.bundle_map()
                    && runtime
                        .player_control_facts(actor, command.game_session_id)
                        .is_ok()
                    && let Ok(position) = runtime.read_actor_position(actor)
                    && let Some(tile) = super::quest_callbacks::native(position.position())
                {
                    map.facts.emit_movement_effect(tile, effect);
                }
            }
            self.refresh_terrain_tools().await;
        }
        disposition(result)
    }
}

/// Crystal actions_holy_water.lua:48–55 emits this feedback after the conversion succeeds.
fn sacred_antler_feedback(
    native: &crate::content::native_gameplay::NativeGameplayState,
    used: &TypedDefinitionRef,
    target: &TypedDefinitionRef,
) -> Option<(&'static str, u16)> {
    if used.production_key != "oteryn:item.tibia.i133"
        || target.production_key != "oteryn:item.tibia.i22008"
    {
        return None;
    }
    let line = carried_cooking_conversion(native, used, target)?.success_message()?;
    // Crystal src/utils/utils_definitions.hpp:70, CONST_ME_MAGIC_GREEN.
    Some((line, 15))
}

async fn sculpture_tile(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
) -> Option<crate::durability::item_mint::GroundPlacement> {
    let mut runtime = admission.runtime.lock().await;
    let at = super::bundle_map_position(&mut runtime, admission.movement_cells(), actor)?;
    pinned_index(&runtime, admission.active_generation)?;
    let pin = runtime.content_pin();
    let position = crate::durability::map_item_mint_audit::map_item_spatial_position(
        u16::try_from(at.at.x).ok()?,
        u16::try_from(at.at.y).ok()?,
        i8::try_from(at.at.floor).ok()?,
    );
    Some(crate::durability::item_mint::GroundPlacement {
        spatial_position: position,
        corpse_ref: b"sculpture-craft-v1".to_vec(),
        map_revision: crate::map::overlay::map_revision(at.map.overlay.base()),
        content_revision: format!(
            "sha256:{}",
            pin.server_artifact_digest()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        ),
        native_room_placement_context: pin.frame_binding_digest().to_vec(),
    })
}

/// Decision used by the real I11 two-carried-item baking handler.
pub(super) fn carried_ingredient_action_allowed(is_dead: bool, spell_idle: bool) -> bool {
    !is_dead && spell_idle
}

fn item_id(key: &str) -> Option<u16> {
    key.strip_prefix("oteryn:item.tibia.i")?.parse().ok()
}

pub(in crate::gameplay_transport) use crate::durability::item_craft::gathering_roll;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_craft_crystal_parity_tests.rs"]
mod crystal_parity_tests;
pub(super) struct FishingRolls {
    pub(super) catch: u32,
    pub(super) shock: u32,
    root: GameplayDecisionRoot,
    occurrence: DecisionOccurrenceId,
}

pub(super) fn fishing_rolls(
    source_digest: [u8; 32],
    session: crate::foundation::GameSessionId,
    command_id: u64,
    intent: &[u8],
) -> Option<FishingRolls> {
    let digest = Sha256::new()
        .chain_update(b"oteryn.fishing.catch.v1")
        .chain_update(session.as_bytes())
        .chain_update(command_id.to_be_bytes())
        .chain_update(intent)
        .finalize();
    let mut occurrence = [0; 16];
    occurrence.copy_from_slice(&digest[..16]);
    let occurrence = DecisionOccurrenceId::from_bytes(occurrence);
    let root = GameplayDecisionRoot::from_bytes(source_digest);
    let catch = deterministic_decision_u64(&root, occurrence, "fishing.catch", 0).ok()?;
    let shock = deterministic_decision_u64(&root, occurrence, "fishing.sewer_shock", 0).ok()?;
    Some(FishingRolls {
        catch: u32::try_from(crate::spell::uniform_draw(catch, 1, 100_000)).ok()?,
        shock: u32::try_from(crate::spell::uniform_draw(shock, 1, 100)).ok()?,
        root,
        occurrence,
    })
}

fn stage_sewer_shock_outfit(
    next: &mut crate::spell::cast::PlayerSpellState,
    native: &crate::content::native_gameplay::NativeGameplayState,
    now: u64,
    rolls: &FishingRolls,
) -> Option<()> {
    use crate::foundation::{
        ApplicationFacts, ConditionDefinition, ConditionSourceKind, ConditionValues,
    };
    let appearance = native
        .spell_appearances()?
        .for_creature("oteryn:creature.skeleton", "definition-r1")?;
    let definition = ConditionDefinition::new(
        "fishing.sewer_shock",
        1,
        ConditionValues::Outfit {
            look_type: appearance.look_type(),
            duration_ms: 4_000,
        },
    )?
    .with_appearance(appearance.selection())?;
    let base_speed = u16::try_from(next.owned_base_speed()).ok()?;
    next.conditions
        .apply(
            &definition,
            None,
            ConditionSourceKind::SelfUse,
            &[],
            &ApplicationFacts {
                now,
                base_speed,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: true,
                decision_root: &rolls.root,
                occurrence: rolls.occurrence,
            },
        )
        .ok()?;
    Some(())
}
