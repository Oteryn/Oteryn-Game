//! ITEM-USE-1c (ITEM-USE-0 §5, §6): the Channel owner's use of food and potions from the main
//! backpack tree or from equipment through a definition hotkey. PREPARE checks the requirements,
//! the gate (one use in flight, `ITEMUSE0-RL-01`, the cooldowns) and `FULL` in the owner lane
//! and starts the cooldown. Only a known commit of the one-item DUR-03 transaction applies the effect.

pub mod arbaziloth_rod;
pub mod condition_potions;
pub mod drome_cube;
pub mod from_memory;
pub mod gourmet;
pub mod premium_scroll;
pub mod rotten_essence;
pub mod temple_scroll;

use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{
    ReferenceItemField, ReferenceItemTarget, ReferenceItemUseRequirements, ReferencePotionRestore,
    ReferenceRestoreResource,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::{CurrentCharacterItemFence, InventoryItem};
#[cfg(any(test, feature = "test-support"))]
use crate::durability::item_use::ItemUseOutcome;
use crate::durability::item_use::concoction::stamina_extension_after;
use crate::durability::item_use::fluid::{
    ItemFluidChange, ItemFluidOutcome, ItemFluidRequest, ItemFluidSplash,
};
use crate::durability::item_use::{ItemUseError, ItemUseFlaskPlan, ItemUseInventory, ItemUseKind};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{
    ApplicationFacts, ChannelRuntimeV1, CommandId, CommandRef, ConditionSourceKind, ExactActorRef,
    GameSessionId, RuntimeScopeRefV1,
};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use crate::spell::cast::CharacterCastFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    EarnedNotice, UseCommand, UseOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::facts::{
    FLUIDS, FOODS, GROUND_FIELDS,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::{
    ConsumableReceipt, DrinkCondition, DrinkEffect, Effect, ITEMUSE0_RL_04_AMBIGUOUS_MS,
    RetainedConsumable, RetainedStaminaExtension, base_vocation, production_ref, record,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt;
use oteryn_protocol_oteryn::world_map::MapDefinition;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};
use std::future::Future;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;
use std::time::Duration;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static FAIL_NEXT_CONSUMABLE_LOOKUP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub static STALL_NEXT_CONSUMABLE_ACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static LOSE_PROMOTION_SCROLL_ACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub static INTERRUPT_PROMOTION_SCROLL_COMMIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(any(test, feature = "test-support"))]
pub fn lose_next_promotion_scroll_ack() {
    LOSE_PROMOTION_SCROLL_ACK.set(true);
}

#[cfg(any(test, feature = "test-support"))]
pub fn interrupt_next_promotion_scroll_commit() {
    INTERRUPT_PROMOTION_SCROLL_COMMIT.set(true);
}

/// Crystal 201189f8, data/scripts/actions/items/foods.lua:101,127-133,144-154.
/// These actions use the donor's food units (12 seconds each) and eat speech.
pub fn crystal_food(definition: &TypedDefinitionRef) -> Option<Effect> {
    if definition.family != "Item" || definition.revision_ref != "definition-r1" {
        return None;
    }
    let units = *FOODS.units.get(&definition.production_key)?;
    Some(Effect::Food {
        seconds: units * 12,
        speech: Some(if units == 0 {
            &FOODS.empty_speech
        } else {
            &FOODS.speech
        }),
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum ConsumableSettlement {
    NotCommitted,
    Committed,
    IssuedUnknown,
}

impl From<Result<bool, ItemUseError>> for ConsumableSettlement {
    fn from(receipt: Result<bool, ItemUseError>) -> Self {
        match receipt {
            Ok(true) => Self::Committed,
            Ok(false) => Self::NotCommitted,
            Err(_) => Self::IssuedUnknown,
        }
    }
}

pub enum UseSource {
    Handle(ItemKey),
    Definition(NonZeroU32),
}

pub fn stamina_handle_binding(handle: NonZeroU64) -> [u8; 32] {
    Sha256::new()
        .chain_update(b"oteryn:stamina-extension-use:v1")
        .chain_update([2])
        .chain_update(handle.get().to_be_bytes())
        .finalize()
        .into()
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static LOSE_STAMINA_ACK: std::cell::Cell<bool>;
}

impl UseSource {
    pub fn stamina_wire_binding(&self) -> Option<[u8; 32]> {
        let hash = Sha256::new().chain_update(b"oteryn:stamina-extension-use:v1");
        Some(
            match self {
                Self::Handle(ItemKey::Instance(id)) => hash.chain_update([0]).chain_update(id),
                Self::Definition(id) => hash.chain_update([1]).chain_update(id.get().to_be_bytes()),
                Self::Handle(_) => return None,
            }
            .finalize()
            .into(),
        )
    }
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    pub fn retain_consumable(
        &self,
        command: UseCommand,
        fence: CurrentCharacterItemFence,
        receipt: ConsumableReceipt,
    ) {
        self.mark_use_receipt(
            command,
            Some(UseReceipt::Consumable(Arc::new(RetainedConsumable {
                fence,
                receipt,
            }))),
        );
    }

    pub fn reward_use_unresolved(
        &self,
        error: &crate::durability::reward_claim_mint::RewardClaimMintError,
    ) -> bool {
        matches!(error,
            crate::durability::reward_claim_mint::RewardClaimMintError::Unavailable(error)
            if oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_use_error(error))
    }

    #[allow(clippy::result_unit_err)]
    pub async fn crystal_write_result(
        &self,
        command: UseCommand,
        write: impl Future<
            Output = Result<
                Option<crate::durability::consume_transform::ConsumeTransformResult>,
                crate::durability::DurabilityError,
            >,
        >,
    ) -> Result<Option<crate::durability::consume_transform::ConsumeTransformResult>, ()> {
        #[cfg(any(test, feature = "test-support"))]
        let write =
            oteryn_gameplay_dispatch_core::gameplay_transport::command_write::test_use_writer(
                write,
            );
        self.transform_use_result(command, write.await)
    }

    #[allow(clippy::result_unit_err)]
    pub fn transform_use_result(
        &self,
        command: UseCommand,
        result: Result<
            Option<crate::durability::consume_transform::ConsumeTransformResult>,
            crate::durability::DurabilityError,
        >,
    ) -> Result<Option<crate::durability::consume_transform::ConsumeTransformResult>, ()> {
        use crate::durability::DurabilityError;
        match result {
            Ok(result) => Ok(result),
            Err(
                error @ (DurabilityError::CommitTransactionTimeout
                | DurabilityError::CommitRejected),
            ) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_use_error(
                    &error,
                );
                self.complete_consumable(command, UseDisposition::Rejected);
                Ok(Some(
                    crate::durability::consume_transform::ConsumeTransformResult {
                        disposition: UseDisposition::Rejected,
                        fresh: false,
                        effects: serde_json::Value::Null,
                        recipe: None,
                    },
                ))
            }
            Err(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_use_error(
                    &error,
                );
                Err(())
            }
        }
    }

    pub fn complete_consumable(&self, command: UseCommand, disposition: UseDisposition) {
        if let Ok(id) = CommandId::new(command.command_id) {
            self.states
                .command_ingress
                .complete_item_use(CommandRef::new(command.game_session_id, id), disposition);
        }
    }

    pub fn finish_resumed_drink(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        if !runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
            || runtime.spell_batch_pending(actor)
        {
            return;
        }
        if let Some((command_id, definition, effect)) = states
            .item_uses
            .gate(runtime, actor, session)
            .and_then(|gate| gate.recovered_drink.take())
        {
            self.apply_drink_effect(
                runtime,
                states,
                actor,
                UseCommand {
                    game_session_id: session,
                    command_id,
                    item_fence: None,
                },
                &definition,
                effect,
            );
        }
    }

    pub fn apply_drink_effect(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        command: UseCommand,
        definition: &TypedDefinitionRef,
        effect: DrinkEffect,
    ) {
        let session = command.game_session_id;
        if let Some(restore) = effect.restore {
            states.analyser.supply(actor, session, definition, 1);
            apply_effect(
                runtime,
                states,
                actor,
                session,
                command.command_id,
                (
                    &Effect::Potion {
                        restores: vec![restore],
                        percent: 100,
                    },
                    false,
                ),
                self.owner_ms(),
            );
        }
        if let Some(condition) = effect.condition {
            apply_drink_condition(
                runtime,
                states,
                actor,
                session,
                command.command_id,
                &condition,
                self.owner_now().get(),
            );
        }
    }

    pub fn owner_ms(&self) -> u64 {
        #[cfg(any(test, feature = "test-support"))]
        {
            let fixed = self
                .states
                .test_owner_time
                .load(std::sync::atomic::Ordering::Relaxed);
            // The injected clock stores semantic microseconds plus one.
            if let Some(micros) = fixed.checked_sub(1) {
                return micros / 1_000;
            }
        }
        u64::try_from(self.clock_origin.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    #[allow(clippy::result_unit_err)]
    pub async fn replay_stamina_handle(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        handle: NonZeroU64,
    ) -> Result<Option<UseOutcome>, ()> {
        let Some(fence) = command.item_fence else {
            return Ok(None);
        };
        if fence.game_session_id != command.game_session_id {
            return Ok(None);
        }
        let binding = stamina_handle_binding(handle);
        let _permit = self.host.spell_lane_permit().await.map_err(|_| ())?;
        let pending = {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            states
                .item_uses
                .gate(&runtime, actor, command.game_session_id)
                .and_then(|gate| gate.stamina_pending.as_deref())
                .filter(|pending| pending.request.command_id == command.command_id)
                .cloned()
        };
        let disposition = if let Some(pending) = pending {
            if matches!(pending.request.kind, ItemUseKind::StaminaExtension { wire_binding, .. } if wire_binding == binding)
            {
                self.finish_stamina_extension(actor, fence, pending)
                    .await
                    .map_err(|_| ())?
            } else {
                UseDisposition::Rejected
            }
        } else {
            match self
                .root
                .replay_stamina_extension(
                    self.character,
                    self.holder,
                    fence,
                    command.command_id,
                    binding,
                )
                .await
            {
                Ok(true) => UseDisposition::Committed,
                Ok(false) => return Ok(None),
                Err(ItemUseError::Unavailable(_)) => return Err(()),
                Err(_) => UseDisposition::Rejected,
            }
        };
        Ok(Some(UseOutcome {
            disposition,
            ..UseOutcome::rejected()
        }))
    }

    // The Channel item-use gate is deliberately closed under named House custody.
    // Use the House inventory proof solely to recognize the Stone's refusal.
    pub async fn is_house_stone(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterItemFence,
        source: &UseSource,
    ) -> bool {
        use crate::durability::quest_state::adventurers_stone::STONE_KEY;
        let (item, definition) = {
            let runtime = self.runtime.lock().await;
            if runtime.house_player_control_facts(actor, session).is_err() {
                return false;
            }
            match source {
                UseSource::Handle(ItemKey::Instance(item)) => (Some(*item), None),
                UseSource::Definition(reference) => {
                    let Some((STONE_KEY, revision)) =
                        oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(&runtime, self.active_generation)
                            .and_then(|index| index.definition_at(*reference))
                    else {
                        return false;
                    };
                    (None, Some(revision))
                }
                UseSource::Handle(_) => return false,
            }
        };
        let budget =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            );
        let Ok(inventory) = budget
            .retry_command_guard(async || {
                self.root
                    .read_house_carried_inventory(
                        self.character,
                        self.holder,
                        fence,
                        *self.channel_id.as_bytes(),
                    )
                    .await
            })
            .await
        else {
            return false;
        };
        inventory
            .backpack
            .iter()
            .flat_map(|bag| &bag.entries)
            .chain(inventory.nested.iter().map(|(_, entry)| entry))
            .any(|entry| {
                let carried = &entry.item;
                carried.definition.production_key == STONE_KEY
                    && item.is_none_or(|item| item == carried.item_instance_id)
                    && definition.is_none_or(|revision| revision == carried.definition.revision_ref)
            })
    }
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    /// I10a: drink from a carried fluid container (Crystal 201189f8
    /// `data/scripts/actions/items/fluids.lua:48-65`, the use on oneself). An empty one is
    /// `NothingToUse` ("It is empty."); otherwise the container is emptied by
    /// `commit_item_fluid` and only a known commit applies the fluid's effect.
    pub async fn drink(
        &self,
        permit: SpellLanePermit,
        actor: ExactActorRef,
        command: &UseCommand,
        fence: CurrentCharacterItemFence,
        change: ItemFluidChange,
    ) -> Result<UseDisposition, UseDisposition> {
        let fluid = change.fluid_before;
        if fluid == 0 {
            return Err(UseDisposition::NothingToUse);
        }
        let request = ItemFluidRequest {
            command_id: command.command_id,
            transaction_id: crate::operator_files::uuid_v7()
                .map_err(|_| UseDisposition::Rejected)?,
            change,
            other: None,
        };
        let dawnport = if fluid == FLUIDS.poison {
            let town = self
                .root
                .read_poison_drink_home_town(self.character, self.holder, fence)
                .await
                .map_err(|_| UseDisposition::Rejected)?;
            town.or_else(|| self.bundle_map()?.overlay.base().subareas.default_town)
                == Some(FLUIDS.dawnport_town)
        } else {
            false
        };
        self.commit_fluid(
            actor,
            command,
            fence,
            request,
            Some((drink_effect(fluid, dawnport), permit)),
        )
        .await
    }

    /// I10a: use a carried fluid container on another carried one (Crystal `fluids.lua:39-48`):
    /// a filled one pours into an empty one, an empty one fills from a filled one. `None` when
    /// either item is not a carried fluid container, so other use-with owners may take it.
    pub async fn pour_fluid(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: ItemKey,
        target: ItemKey,
    ) -> Option<UseOutcome> {
        let (ItemKey::Instance(source), ItemKey::Instance(target)) = (source, target) else {
            return None;
        };
        let native = self.active_generation?.native_gameplay()?;
        let disposition = match self
            .pour_fluid_between(actor, &command, native, source, target)
            .await
        {
            Some(Ok(disposition) | Err(disposition)) => disposition,
            None => return None,
        };
        Some(UseOutcome {
            disposition,
            committed: None,
            earned: EarnedNotice::NoneEarned,
            reward_granted: None,
            gate_message_id: None,
            potion_utterance: None,
            refusal_detail: None,
        })
    }

    /// I10a production USE_WITH owner for a map fluid source or ordinary ground object.
    pub async fn use_fluid_map(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: ItemKey,
        target: oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> Option<UseOutcome> {
        let ItemKey::Instance(source) = source else {
            return None;
        };
        let fence = command.item_fence?;
        let native = self.active_generation?.native_gameplay()?;
        let inventory = self.use_inventory(fence).await.ok()?;
        let RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = fence.runtime_scope
        else {
            return Some(UseOutcome::rejected());
        };
        let backpack = inventory.backpack.as_ref()?;
        let entry = backpack
            .entries
            .iter()
            .chain(inventory.nested.iter().map(|(_, e)| e))
            .find(|e| e.item.item_instance_id == source)?;
        if !record(native, &entry.item.definition)
            .is_some_and(|r| matches!(r.semantics.fluid, ReferenceItemField::Known(_)))
        {
            return None;
        }
        let placement = target.placement.clone();
        let base_target_item = {
            let mut runtime = self.runtime.lock().await;
            let at = oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(&mut runtime, self.movement_cells(), actor)?;
            let facts = at.map.facts.pinned();
            let map = oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapViewSource {
                overlay: &at.map.overlay,
                facts: &facts,
                content_generation: at.content_generation,
                reset_epoch: self.reset_epoch,
            };
            let resolved =
                oteryn_gameplay_dispatch_core::gameplay_transport::world_map::resolve_map_target(
                    &map,
                    &target,
                    |_| None::<()>,
                )
                .ok()?;
            if !fluid_map_target_in_range(
                at.at.x,
                at.at.y,
                at.at.floor,
                i32::from(resolved.pos.x),
                i32::from(resolved.pos.y),
                i16::from(resolved.pos.floor),
            ) {
                return Some(UseOutcome {
                    disposition: UseDisposition::TooFar,
                    ..UseOutcome::rejected()
                });
            }
            let tile =
                crate::map::view::compose_tile(&at.map.overlay, &facts, resolved.pos).ok()??;
            tile.entries
                .iter()
                .find(|entry| {
                    entry.source.key()
                        == crate::map::view::MapEntryKey::Base(resolved.placement_key)
                })
                .and_then(|entry| match entry.facts.definition {
                    MapDefinition::Item(reference) => {
                        let index = native.item_index()?;
                        let definition = oteryn_gameplay_dispatch_core::gameplay_transport::item_look::typed_definition(index, reference)?;
                        definition
                            .production_key
                            .strip_prefix("oteryn:item.tibia.i")?
                            .parse::<u32>()
                            .ok()
                    }
                    _ => None,
                })
        };
        // Only read durable splash objects after the complete map target/range validation.
        // Refused USE_WITH commands must not mutate (or otherwise refresh) map state.
        let splashes = self
            .root
            .refresh_item_fluid_splashes(
                self.character,
                *world_id.as_bytes(),
                *channel_id.as_bytes(),
            )
            .await
            .ok()?;
        let target_item = splashes
            .iter()
            .find(|splash| splash.placement == placement)
            .map(|splash| splash.splash_item_id)
            .or(base_target_item)?;
        let before = inventory.fluids.get(&source).copied().unwrap_or(0);
        let (after, splash) = if before == 0 {
            (fluid_source_subtype(target_item)?, None)
        } else {
            if fluid_source_subtype(target_item).is_some() {
                return Some(UseOutcome {
                    disposition: UseDisposition::NothingToUse,
                    ..UseOutcome::rejected()
                });
            }
            // Crystal 201189f8 data/scripts/actions/items/fluids.lua:66-81; the first stage of
            // 2886 lasts 45 seconds (imports/canary/items-xml/items.xml:6170-6181).
            (
                0,
                Some(ItemFluidSplash {
                    placement,
                    fluid_subtype: before,
                    splash_item_id: GROUND_FIELDS.splash_id,
                    lifetime_millis: GROUND_FIELDS.splash_ms,
                }),
            )
        };
        let transaction_id = crate::operator_files::uuid_v7().ok()?;
        let request = ItemFluidRequest {
            command_id: command.command_id,
            transaction_id,
            change: ItemFluidChange {
                item_instance_id: source,
                definition: entry.item.definition.clone(),
                fluid_before: before,
                fluid_after: after,
            },
            other: None,
        };
        let disposition = self
            .commit_fluid_at(actor, &command, fence, request, splash, None)
            .await
            .unwrap_or_else(|d| d);
        Some(UseOutcome {
            disposition,
            ..UseOutcome::rejected()
        })
    }

    pub async fn settle_pending_stamina_extension(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        if !self
            .states
            .spell_states
            .lock()
            .await
            .item_uses
            .stamina_extension_pending(actor, session)
        {
            return true;
        }
        let Ok(_permit) = self.host.spell_lane_permit().await else {
            return false;
        };
        let pending = {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            let Some(gate) = states.item_uses.gate(&runtime, actor, session) else {
                return false;
            };
            gate.stamina_pending.clone()
        };
        let Some(request) = pending else {
            return true;
        };
        let Ok(Some(fence)) = self.current_quest_fence(session).await else {
            return false;
        };
        self.finish_stamina_extension(actor, fence.item_fence(), *request)
            .await
            .is_ok()
    }

    pub async fn finish_stamina_extension(
        &self,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
        pending: RetainedStaminaExtension,
    ) -> Result<UseDisposition, UseDisposition> {
        let RetainedStaminaExtension { request, wire } = pending;
        let ItemUseKind::StaminaExtension { minutes_before, .. } = request.kind else {
            return Err(UseDisposition::Rejected);
        };
        let session = fence.game_session_id;
        let id = request.command_id;
        let source = request.source_item_instance_id;
        let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
        slot.observe_loop_training();
        let commit =
            self.root
                .commit_item_use_with_wire(self.character, self.holder, fence, request, wire);
        let bound = Duration::from_millis(ITEMUSE0_RL_04_AMBIGUOUS_MS);
        let result = tokio::time::timeout(bound, commit).await;
        #[cfg(any(test, feature = "test-support"))]
        let result = if matches!(result, Ok(Ok(ItemUseOutcome::Written { .. })))
            && LOSE_STAMINA_ACK.try_with(|lose| lose.replace(false)) == Ok(true)
        {
            Ok(Err(ItemUseError::Unavailable(
                crate::durability::DurabilityError::CommitOutcomeUnknown,
            )))
        } else {
            result
        };
        let disposition = match result {
            Ok(Ok(_)) => UseDisposition::Committed,
            Ok(Err(ItemUseError::StaleState)) => UseDisposition::StaleState,
            Ok(Err(ItemUseError::Cooldown)) => UseDisposition::Exhausted,
            Ok(Err(ItemUseError::Unavailable(_))) | Err(_) => return Err(UseDisposition::Rejected),
            Ok(Err(_)) => UseDisposition::Rejected,
        };
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if let Some(gate) = states.item_uses.gate(&runtime, actor, session) {
            if let Ok(command) = crate::foundation::CommandId::new(id) {
                let reference = crate::foundation::CommandRef::new(session, command);
                if (self.states.command_ingress.pending(reference)
                    || self.states.command_ingress.reconcilable(reference))
                    && self
                        .states
                        .command_ingress
                        .complete_item_use(reference, disposition)
                        .is_none()
                {
                    return Err(UseDisposition::Rejected);
                }
            }
            gate.stamina_pending = None;
            gate.unspendable.retain(|item| *item != source);
            gate.settle(id, disposition, &[]);
            // A retained request may be acknowledged by replay. Only its live pending owner
            // publishes the gain; historical reads on their own never update live stamina.
            if disposition == UseDisposition::Committed {
                states.publish_stamina_extension(
                    &runtime,
                    actor,
                    session,
                    minutes_before,
                    stamina_extension_after(minutes_before),
                );
            }
        }
        Ok(disposition)
    }

    pub async fn pour_fluid_between(
        &self,
        actor: ExactActorRef,
        command: &UseCommand,
        native: &NativeGameplayState,
        source: [u8; 16],
        target: [u8; 16],
    ) -> Option<Result<UseDisposition, UseDisposition>> {
        let Some(fence) = command.item_fence else {
            return Some(Err(UseDisposition::Rejected));
        };
        let inventory = match self.use_inventory(fence).await {
            Ok(inventory) => inventory,
            Err(_) => return Some(Err(UseDisposition::Rejected)),
        };
        let carried = |id: [u8; 16]| {
            let backpack = inventory.backpack.as_ref()?;
            let entry = backpack
                .entries
                .iter()
                .chain(inventory.nested.iter().map(|(_, entry)| entry))
                .find(|entry| entry.item.item_instance_id == id)?;
            let record = record(native, &entry.item.definition)?;
            matches!(record.semantics.fluid, ReferenceItemField::Known(_)).then(|| {
                let fluid = inventory.fluids.get(&id).copied().unwrap_or(0);
                (entry.item.definition.clone(), fluid)
            })
        };
        let ((source_definition, from), (target_definition, to)) =
            (carried(source)?, carried(target)?);
        if source == target {
            return Some(Err(UseDisposition::NothingToUse));
        }
        // Only a whole move between a filled and an empty container is modelled; pouring onto
        // the ground (`fluids.lua:66-81`, pool 2886) is not (`PARITY_PENDING`).
        let fluid = match (from, to) {
            (0, 0) => return Some(Err(UseDisposition::NothingToUse)),
            (0, fluid) | (fluid, 0) => fluid,
            _ => return Some(Err(UseDisposition::Rejected)),
        };
        let change = |item, definition, before| ItemFluidChange {
            item_instance_id: item,
            definition,
            fluid_before: before,
            fluid_after: if before == 0 { fluid } else { 0 },
        };
        let Ok(transaction_id) = crate::operator_files::uuid_v7() else {
            return Some(Err(UseDisposition::Rejected));
        };
        let request = ItemFluidRequest {
            command_id: command.command_id,
            transaction_id,
            change: change(source, source_definition, from),
            other: Some(change(target, target_definition, to)),
        };
        // Lock order (SPELL-LOCK-2 §1.2): the lane before any Channel guard, as every use.
        let Some(_permit) = self.host.optional_spell_lane_permit().await else {
            return Some(Err(UseDisposition::Rejected));
        };
        {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            let session = command.game_session_id;
            if states.is_dead(actor) || !states.spell_idle(&runtime, actor, session) {
                return Some(Err(UseDisposition::Rejected));
            }
            let Some(gate) = states.item_uses.gate(&runtime, actor, session) else {
                return Some(Err(UseDisposition::Rejected));
            };
            if let Err(disposition) = gate.admit(command.command_id, self.owner_ms()) {
                return Some(Err(disposition));
            }
        }
        Some(
            self.commit_fluid(actor, command, fence, request, None)
                .await,
        )
    }

    /// PREPARE, commit and settle of one fluid command; only a known commit applies `restore`.
    pub async fn commit_fluid(
        &self,
        actor: ExactActorRef,
        command: &UseCommand,
        fence: CurrentCharacterItemFence,
        request: ItemFluidRequest,
        drink: Option<(DrinkEffect, SpellLanePermit)>,
    ) -> Result<UseDisposition, UseDisposition> {
        self.commit_fluid_at(actor, command, fence, request, None, drink)
            .await
    }

    pub async fn commit_fluid_at(
        &self,
        actor: ExactActorRef,
        command: &UseCommand,
        fence: CurrentCharacterItemFence,
        request: ItemFluidRequest,
        splash: Option<ItemFluidSplash>,
        drink: Option<(DrinkEffect, SpellLanePermit)>,
    ) -> Result<UseDisposition, UseDisposition> {
        let session = command.game_session_id;
        let reserved: Vec<_> = fluid_sources(&request).collect();
        {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            let gate = states.item_uses.gate(&runtime, actor, session);
            let gate = gate.ok_or(UseDisposition::Rejected)?;
            if reserved.iter().any(|id| gate.unspendable.contains(id)) {
                return Err(UseDisposition::StaleState);
            }
            gate.start_drink(self.owner_ms())?;
            gate.unspendable.extend_from_slice(&reserved);
        }
        let splash_cue = splash.as_ref().and_then(|splash| {
            let (digest, key) = splash.placement.split_at_checked(32)?;
            let map = self.bundle_map()?;
            if digest != map.overlay.base().digest() {
                return None;
            }
            let (at, _) = crate::map::view::placement_of(u64::from_be_bytes(key.try_into().ok()?))?;
            Some((map, at, splash.fluid_subtype))
        });
        let (effect, mut permit) = match drink {
            Some((effect, permit)) => (Some(effect), Some(permit)),
            None => (None, None),
        };
        self.retain_consumable(
            *command,
            fence,
            ConsumableReceipt::Fluid(request.clone(), effect.clone()),
        );
        let wire = original_consumable_wire(*command);
        let commit = self.root.commit_item_fluid_with_wire(
            self.character,
            self.holder,
            fence,
            request.clone(),
            splash,
            wire.clone(),
        );
        #[cfg(any(test, feature = "test-support"))]
        let commit = async {
            if STALL_NEXT_CONSUMABLE_ACK.replace(false) {
                return crate::durability::with_stalled_commit_response(commit)
                    .await
                    .0;
            }
            commit.await
        };
        // The durability pass classifies its own deadline. Dropping it here could
        // race the receipt read against a still-running COMMIT.
        let (disposition, apply_drink) = match commit.await {
            Ok(ItemFluidOutcome::Written) => (UseDisposition::Committed, true),
            Ok(ItemFluidOutcome::AlreadyCommitted) => (UseDisposition::Committed, false),
            Err(ItemUseError::StaleState) => (UseDisposition::StaleState, false),
            Err(error) if oteryn_gameplay_dispatch_core::gameplay_transport::item_use::drome_cube::item_use_commit_unknown(&error) => {
                drop(permit.take());
                let retry = oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(self.root);
                let receipt = crate::gameplay_transport::item_craft::retry_item_use_holder(&retry, async || {
                    self.root
                        .read_item_fluid_receipt(
                            self.character,
                            fence,
                            request.clone(),
                            wire.clone(),
                        )
                        .await
                })
                .await;
                #[cfg(any(test, feature = "test-support"))]
                let receipt = fail_consumable_lookup(receipt);
                match ConsumableSettlement::from(receipt) {
                    ConsumableSettlement::Committed => {
                        if effect.is_some() {
                            permit = self.host.optional_spell_lane_permit().await;
                            if permit.is_none() {
                                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_unresolved();
                                return Err(UseDisposition::Rejected);
                            }
                        }
                        (UseDisposition::Committed, true)
                    }
                    ConsumableSettlement::NotCommitted => (UseDisposition::Rejected, false),
                    ConsumableSettlement::IssuedUnknown => {
                        oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_unresolved();
                        return Err(UseDisposition::Rejected);
                    }
                }
            }
            Err(error) => {
                if let ItemUseError::Unavailable(error) = error {
                    oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_use_error(&error);
                }
                (UseDisposition::Rejected, false)
            }
        };
        if apply_drink && let Some((map, at, subtype)) = splash_cue {
            self.host.publish_quest_ground_add(map, at, None, subtype);
        }
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if apply_drink && let Some(effect) = effect {
            if !runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
            {
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_unresolved(
                );
                return Err(UseDisposition::Rejected);
            }
            self.apply_drink_effect(
                &runtime,
                &mut states,
                actor,
                *command,
                &request.change.definition,
                effect,
            );
        }
        if let Some(gate) = states.item_uses.gate(&runtime, actor, session) {
            gate.settle_consumable(command.command_id, disposition, &reserved);
        }
        self.complete_consumable(*command, disposition);
        Ok(disposition)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn fail_consumable_lookup(receipt: Result<bool, ItemUseError>) -> Result<bool, ItemUseError> {
    if FAIL_NEXT_CONSUMABLE_LOOKUP.replace(false) {
        return Err(ItemUseError::Unavailable(
            crate::durability::DurabilityError::Unavailable,
        ));
    }
    receipt
}

pub fn fluid_sources(request: &ItemFluidRequest) -> impl Iterator<Item = [u8; 16]> {
    std::iter::once(request.change.item_instance_id)
        .chain(request.other.as_ref().map(|other| other.item_instance_id))
}

pub fn original_consumable_wire(command: UseCommand) -> Vec<u8> {
    let Ok(id) = CommandId::new(command.command_id) else {
        return Vec::new();
    };
    oteryn_gameplay_dispatch_core::gameplay_transport::connection::routing::receipt::original_wire(
        CommandRef::new(command.game_session_id, id),
        oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
    )
    .unwrap_or_default()
}

pub fn fluid_map_target_in_range(ax: i32, ay: i32, af: i16, tx: i32, ty: i32, tf: i16) -> bool {
    af == tf && ax.abs_diff(tx) <= 1 && ay.abs_diff(ty) <= 1
}

/// Crystal 201189f8 `data-global/scripts/actions/other/fluids.lua:151-153` copies
/// the target's `items.xml` `fluidsource`, in the modern Item subtype namespace.
/// These are the source objects present in the pinned donor XML used by Oteryn.
pub fn fluid_source_subtype(id: u32) -> Option<u8> {
    FLUIDS
        .sources
        .iter()
        .find_map(|&(lo, hi, fluid)| (lo..=hi).contains(&id).then_some(fluid))
}

/// Crystal `data-global/scripts/actions/other/fluids.lua:130-135` drink effects.
pub fn drink_restore(fluid: u8) -> Option<ReferencePotionRestore> {
    FLUIDS
        .restores
        .iter()
        .find(|(id, _)| *id == fluid)
        .map(|(_, restore)| restore.clone())
}

pub fn drink_effect(fluid: u8, dawnport: bool) -> DrinkEffect {
    DrinkEffect {
        restore: drink_restore(fluid),
        condition: match fluid {
            id if FLUIDS.drunk.contains(&id) => Some(DrinkCondition::Drunk),
            id if id == FLUIDS.poison => Some(DrinkCondition::Poison { dawnport }),
            _ => None,
        },
    }
}

pub fn apply_drink_condition(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    command_id: u64,
    condition: &DrinkCondition,
    now_us: u64,
) {
    if states.is_dead(actor) {
        return;
    }
    let Some(current) = states.get(runtime, actor, session) else {
        return;
    };
    let Some(definition) = condition.definition(current.vitals().health) else {
        return;
    };
    let mut next = current.clone();
    let mut conditions = current.owned_conditions().clone();
    let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
    let facts = ApplicationFacts {
        now: now_us,
        base_speed: u16::try_from(current.owned_base_speed()).unwrap_or(u16::MAX),
        mana_shield_capacity: 0,
        target_reentry_protected: false,
        source_reentry_protected: false,
        target_is_player: true,
        decision_root: &root,
        occurrence: DecisionOccurrenceId::from_bytes(occurrence(actor, session, command_id)),
    };
    let applied = if definition.source_damage_schedule().is_some() {
        conditions.apply_forced_self_damage_schedule(&definition, &facts)
    } else {
        conditions.apply(&definition, None, ConditionSourceKind::SelfUse, &[], &facts)
    };
    if applied.is_ok()
        && next
            .apply_batch_conditions(current.owned_conditions(), &conditions)
            .is_ok()
        && next.advance_batch_revision().is_ok()
    {
        let _ = states.commit(runtime, actor, session, next);
    }
}

#[allow(clippy::result_unit_err)]
pub fn unix_ms() -> Result<i64, ()> {
    let elapsed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| ())?;
    i64::try_from(elapsed.as_millis()).map_err(|_| ())
}

/// The flask output (§4.1): a compatible stack with room, else a fresh entry, else `Missing`
/// (`PARITY_PENDING` until ITEM-MOVE-2b). `None` when content names no flask.
pub fn flask_plan(
    native: &NativeGameplayState,
    inventory: &ItemUseInventory,
    source: &InventoryItem,
    flask: &ReferenceItemField<ReferenceItemTarget>,
) -> Result<ItemUseFlaskPlan, UseDisposition> {
    let target = match flask {
        ReferenceItemField::NotApplicable => return Ok(ItemUseFlaskPlan::None),
        ReferenceItemField::Known(target) => target,
        _ => return Err(UseDisposition::NothingToUse),
    };
    let definition = native
        .item_policy(&target.key, &target.revision)
        .map(|policy| production_ref(policy.record()))
        .ok_or(UseDisposition::NothingToUse)?;
    inventory
        .plan_flask_for_item(source, definition, || crate::operator_files::uuid_v7().ok())
        .map_err(|_| UseDisposition::Rejected)
}

/// Level, magic level and vocation from content (§6.2). A value content does not know is not
/// enforced (`PARITY_PENDING`: food carries none); a conflicting one fails closed.
pub fn requirements_met(
    requirements: &ReferenceItemField<ReferenceItemUseRequirements>,
    facts: CharacterCastFacts,
) -> bool {
    fn holds<T>(field: &ReferenceItemField<T>, check: impl FnOnce(&T) -> bool) -> bool {
        match field {
            ReferenceItemField::Known(value) => check(value),
            ReferenceItemField::Conflict => false,
            ReferenceItemField::Unknown | ReferenceItemField::NotApplicable => true,
        }
    }
    holds(requirements, |requirements| {
        holds(&requirements.min_level, |min| {
            facts.level >= u32::from(*min)
        }) && holds(&requirements.min_magic_level, |min| {
            facts.magic_level >= u32::from(*min)
        }) && holds(&requirements.vocations, |vocations| {
            vocations.contains(&base_vocation(facts.vocation))
        })
    })
}

/// PRIMARY COMMIT of the effect after a known commit (§5). An actor that died or left meanwhile
/// gets nothing and the unit stays spent. A potion's restore is drawn from the owner stream bound
/// to the CommandRef and committed by the same health/mana credit primitives the spell pipeline
/// uses (`HealingOrigin::ItemUse` marks it outside Sustain's qualified scope: no stance scales it).
pub fn apply_effect(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    command_id: u64,
    (effect, vintage_bonus): (&Effect, bool),
    now_ms: u64,
) {
    match effect {
        Effect::Food { seconds, .. } => {
            // Checked FULL at PREPARE; with one use in flight it cannot have filled since.
            if *seconds > 0 {
                let _ = states.apply_food(runtime, actor, session, *seconds, now_ms);
            }
        }
        Effect::Potion { restores, percent } => {
            let root =
                GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
            let decision = DecisionOccurrenceId::from_bytes(occurrence(actor, session, command_id));
            for (index, restore) in (0_u64..).zip(restores) {
                let value = deterministic_decision_u64(&root, decision, "item.use.draw", index)
                    .unwrap_or(0);
                let drawn = crate::spell::uniform_draw(
                    value,
                    i64::from(restore.min),
                    i64::from(restore.max),
                );
                let amount = crate::durability::world_event::vintage::restore(
                    u64::try_from(drawn).unwrap_or(0).saturating_mul(*percent) / 100,
                    vintage_bonus,
                );
                let _ = match restore.resource {
                    ReferenceRestoreResource::Health => {
                        states.apply_health_gain(runtime, actor, session, amount)
                    }
                    ReferenceRestoreResource::Mana => {
                        states.apply_mana_gain(runtime, actor, session, amount)
                    }
                };
            }
        }
    }
}

/// The occurrence of one item use, bound to its CommandRef and actor like a spell cast's.
pub fn occurrence(actor: ExactActorRef, session: GameSessionId, command_id: u64) -> [u8; 16] {
    let digest = Sha256::new()
        .chain_update(b"oteryn:item-use-occurrence:v1")
        .chain_update(actor.placement_identity())
        .chain_update(session.as_bytes())
        .chain_update(command_id.to_be_bytes())
        .finalize();
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes
}
