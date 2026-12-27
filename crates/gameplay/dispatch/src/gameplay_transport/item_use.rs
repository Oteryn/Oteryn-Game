//! ITEM-USE-1c (ITEM-USE-0 §5, §6): the Channel owner's use of food and potions from the main
//! backpack tree or from equipment through a definition hotkey. PREPARE checks the requirements,
//! the gate (one use in flight, `ITEMUSE0-RL-01`, the cooldowns) and `FULL` in the owner lane
//! and starts the cooldown. Only a known commit of the one-item DUR-03 transaction applies the effect.

mod arbaziloth_rod;
#[path = "drome_cube_use.rs"]
pub(super) mod drome_cube;
pub(super) mod from_memory;
#[path = "item_use_gourmet.rs"]
pub(super) mod gourmet;
pub(super) mod premium_scroll;
mod rotten_essence;
mod soul_war_source;
#[path = "item_use_temple_scroll.rs"]
pub(super) mod temple_scroll;

use std::future::Future;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;
use std::time::Duration;

use oteryn_gameplay_items::concoctions::Concoction;
use oteryn_gameplay_items::hotkey_search::HotkeyRefusal;
#[cfg(test)]
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
use sha2::Sha256;

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::RetainedConsumable;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::record;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::{
    ConsumableReceipt, DrinkEffect, Effect, hireling_refusal,
};

use super::ComposedFreshAdmission;
use super::actor_spell::ChannelSpellStates;
use super::connection::{EarnedNotice, UseCommand, UseOutcome};
use super::item_view::ItemKey;
#[cfg(test)]
use crate::content::ReferenceBaseVocation;
use crate::content::native_gameplay::{ItemProfileRecord, NativeGameplayState};
use crate::content::{
    ActiveGeneration, ReferenceItemConsumption, ReferenceItemField, ReferenceItemTarget,
};
#[cfg(test)]
use crate::content::{
    ReferenceItemUseRequirements, ReferencePotionRestore, ReferenceRestoreResource,
};
use crate::durability::character_authority::SERVER_BUILD_ID;
use crate::durability::consume_transform::ConsumeTransformFences;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::{BackpackEntry, CurrentCharacterItemFence, InventoryItem};
use crate::durability::item_use::fluid::ItemFluidChange;
use crate::durability::item_use::premium_scroll::is_premium_scroll;
use crate::durability::item_use::promotion_scroll::{
    self, PromotionScrollOutcome, PromotionScrollReceiptKey,
};
use crate::durability::item_use::{
    ItemUseError, ItemUseFlaskPlan, ItemUseInventory, ItemUseKind, ItemUseOutcome, ItemUseRequest,
};
use crate::durability::spell_owner_commit::SpellLanePermit;
#[cfg(test)]
use crate::foundation::DamageSchedule;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, RuntimeScopeRefV1};
use crate::foundation::{CommandId, CommandRef};
use crate::interaction_chest_use::entry_chest;
#[cfg(test)]
use crate::spell::Vocation;
use crate::spell::actor_conditions::eat_food;
#[cfg(test)]
use crate::spell::cast::CharacterCastFacts;
use oteryn_protocol_oteryn::world_object::UseDisposition;

#[path = "condition_potions.rs"]
pub(super) mod condition_potions;
pub(super) use condition_potions::utterance as condition_potion_utterance;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::ITEMUSE0_RL_01_USES_PER_SECOND;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::ItemUseGates;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::{
    CooldownClass, ITEMUSE0_RL_04_AMBIGUOUS_MS,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::ItemUseGate;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::RetainedStaminaExtension;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::facts::PROMOTION_SCROLL;
use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::{
    ConsumableSettlement, UseSource, apply_effect, crystal_food, flask_plan, fluid_sources,
    original_consumable_wire, requirements_met, stamina_handle_binding, unix_ms,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::{
    FAIL_NEXT_CONSUMABLE_LOOKUP, INTERRUPT_PROMOTION_SCROLL_COMMIT, LOSE_PROMOTION_SCROLL_ACK,
    STALL_NEXT_CONSUMABLE_ACK, drink_restore, fail_consumable_lookup, fluid_map_target_in_range,
    fluid_source_subtype,
};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::{interrupt_next_promotion_scroll_commit, lose_next_promotion_scroll_ack};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::LOSE_STAMINA_ACK;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn retain_consumable(
        &self,
        command: UseCommand,
        fence: CurrentCharacterItemFence,
        receipt: ConsumableReceipt,
    ) {
        self.items().retain_consumable(command, fence, receipt);
    }

    pub(super) fn reward_use_unresolved(
        &self,
        error: &crate::durability::reward_claim_mint::RewardClaimMintError,
    ) -> bool {
        self.items().reward_use_unresolved(error)
    }

    pub(super) async fn crystal_write_result(
        &self,
        command: UseCommand,
        write: impl Future<
            Output = Result<
                Option<crate::durability::consume_transform::ConsumeTransformResult>,
                crate::durability::DurabilityError,
            >,
        >,
    ) -> Result<Option<crate::durability::consume_transform::ConsumeTransformResult>, ()> {
        self.items().crystal_write_result(command, write).await
    }

    pub(super) fn transform_use_result(
        &self,
        command: UseCommand,
        result: Result<
            Option<crate::durability::consume_transform::ConsumeTransformResult>,
            crate::durability::DurabilityError,
        >,
    ) -> Result<Option<crate::durability::consume_transform::ConsumeTransformResult>, ()> {
        self.items().transform_use_result(command, result)
    }

    pub(super) fn complete_consumable(&self, command: UseCommand, disposition: UseDisposition) {
        self.items().complete_consumable(command, disposition);
    }

    pub(super) async fn recover_consumable(
        &self,
        actor: Option<ExactActorRef>,
        command: UseCommand,
        wire: &[u8],
        receipt: &ConsumableReceipt,
    ) -> Option<()> {
        let fence = command.item_fence?;
        let reference = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).ok()?,
        );
        let _condition_permit = if matches!(
            receipt,
            ConsumableReceipt::ConditionPotion | ConsumableReceipt::ItemUse(_, Some(_), _)
        ) {
            Some(self.optional_spell_lane_permit().await?)
        } else {
            None
        };
        let committed = match receipt {
            ConsumableReceipt::RottenEssence(original, input) => {
                self.root
                    .reconcile_rotten_essence_use(self.character, *original, input)
                    .await
                    .ok()?
                    .is_some()
                    || input.already_held()
            }
            ConsumableReceipt::ItemUse(request, _, equipped) => self
                .root
                .read_item_use_receipt_from(self.character, fence, request.clone(), *equipped)
                .await
                .ok()?,
            ConsumableReceipt::ConditionPotion => self
                .root
                .replay_settled_use(
                    crate::durability::command_replay::ReceiptKey {
                        command: reference,
                        command_type: oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
                        payload: wire,
                    },
                    fence,
                )
                .await
                .ok()?
                .is_some_and(|receipt| {
                    !matches!(
                        receipt,
                        crate::durability::command_replay::CommandReceipt::Stale
                    )
                }),
            ConsumableReceipt::WealthDuplex(request) => self
                .root
                .read_wealth_duplex_receipt(self.character, fence, request.clone(), wire.to_vec())
                .await
                .ok()?,
            ConsumableReceipt::Fluid(request, _) => self
                .root
                .read_item_fluid_receipt(self.character, fence, request.clone(), wire.to_vec())
                .await
                .ok()?,
            ConsumableReceipt::KooldownAid => self
                .root
                .read_retained_kooldown_aid_receipt(self.character, fence, reference, wire.to_vec())
                .await
                .ok()?,
        };
        let disposition = if committed {
            UseDisposition::Committed
        } else {
            UseDisposition::Rejected
        };
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let ingress = &self.states.command_ingress;
        if !ingress.pending_reconciliation(reference) {
            return Some(());
        }
        // ITEM-USE-0: reconciliation proves the spend, but never grants a late
        // food regeneration or restore-potion effect.
        if let (Some(actor), ConsumableReceipt::RottenEssence(_, input)) = (actor, receipt) {
            let gate = rotten_essence::gate(&mut states, &runtime, actor, command.game_session_id);
            gate.essence_pending = None;
            gate.settle_consumable(
                command.command_id,
                disposition,
                &[input.item.source_item_instance_id],
            );
        }
        if let Some(actor) = actor
            && let Some(gate) = states
                .item_uses
                .gate(&runtime, actor, command.game_session_id)
        {
            match receipt {
                ConsumableReceipt::ItemUse(request, _, _) => {
                    gate.settle_consumable(
                        command.command_id,
                        disposition,
                        &[request.source_item_instance_id],
                    );
                }
                ConsumableReceipt::RottenEssence(..) => {}
                ConsumableReceipt::ConditionPotion => {}
                ConsumableReceipt::KooldownAid if committed => {
                    gate.recover_kooldown_aid(command.command_id, wire);
                }
                ConsumableReceipt::KooldownAid => {
                    gate.finish_cube(command.command_id, disposition);
                }
                ConsumableReceipt::WealthDuplex(request) => {
                    gate.settle_consumable(
                        command.command_id,
                        disposition,
                        &[request.source_item_instance_id],
                    );
                }
                ConsumableReceipt::Fluid(request, effect) => {
                    if let Some(effect) = effect
                        && committed
                    {
                        gate.recovered_drink = Some((
                            command.command_id,
                            request.change.definition.clone(),
                            effect.clone(),
                        ));
                    }
                    let reserved: Vec<_> = fluid_sources(request).collect();
                    gate.settle_consumable(command.command_id, disposition, &reserved);
                }
            }
        }
        ingress.complete_item_use(reference, disposition)
    }

    pub(super) fn finish_resumed_drink(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        self.items()
            .finish_resumed_drink(runtime, states, actor, session);
    }

    fn apply_drink_effect(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        command: UseCommand,
        definition: &TypedDefinitionRef,
        effect: DrinkEffect,
    ) {
        self.items()
            .apply_drink_effect(runtime, states, actor, command, definition, effect);
    }

    pub(super) fn owner_ms(&self) -> u64 {
        self.items().owner_ms()
    }

    /// One `USE` of the carried-tree entry `item` under capability 15.
    pub(super) async fn use_backpack_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> UseOutcome {
        self.use_carried_item(actor, command, UseSource::Handle(item), None)
            .await
    }

    /// BAGS-0 §8: field 5 searches closed bags as well as equipment and open containers.
    pub(super) async fn use_item_definition(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        definition: NonZeroU32,
    ) -> UseOutcome {
        self.use_carried_item(actor, command, UseSource::Definition(definition), None)
            .await
    }

    /// Let the carried essence owner select its recipe before a House decoration
    /// handler applies its single-instance source requirements.
    pub(super) async fn use_rotten_essence_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> Option<UseOutcome> {
        let result = Box::pin(rotten_essence::use_essence(
            self,
            actor,
            command,
            &UseSource::Handle(item),
        ))
        .await?;
        let disposition = match result {
            Ok(disposition) | Err(disposition) => disposition,
        };
        Some(UseOutcome {
            disposition,
            ..UseOutcome::rejected()
        })
    }

    pub(super) async fn complete_carried_use(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
        handle: Option<NonZeroU64>,
    ) -> Option<UseOutcome> {
        if let Some(outcome) = self.use_coin(actor, command, item, false).await {
            return outcome;
        }
        if let Some(outcome) = self.use_reward_bag(actor, command, item).await {
            return outcome;
        }
        if let Some(outcome) = self.use_lottery_ticket(actor, command, item).await {
            return outcome;
        }
        if let Some(outcome) = self.try_moonsnow_fiddle(actor, command, item).await {
            return Some(outcome);
        }
        if let Some(outcome) = self.use_converter_item(actor, command, item).await {
            return outcome;
        }
        if let Some(outcome) = self.use_timed_item(actor, command, item).await {
            return outcome;
        }
        Some(
            self.use_carried_item(actor, command, UseSource::Handle(item), handle)
                .await,
        )
    }

    pub(super) async fn replay_stamina_handle(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        handle: NonZeroU64,
    ) -> Result<Option<UseOutcome>, ()> {
        self.items()
            .replay_stamina_handle(actor, command, handle)
            .await
    }

    async fn is_house_stone(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterItemFence,
        source: &UseSource,
    ) -> bool {
        self.items()
            .is_house_stone(actor, session, fence, source)
            .await
    }

    async fn use_carried_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: UseSource,
        handle: Option<NonZeroU64>,
    ) -> UseOutcome {
        let mut potion_utterance = None;
        let disposition = match self
            .item_use(actor, command, source, handle, &mut potion_utterance)
            .await
        {
            Ok(disposition) | Err(disposition) => disposition,
        };
        UseOutcome {
            disposition,
            committed: None,
            earned: EarnedNotice::NoneEarned,
            reward_granted: None,
            gate_message_id: None,
            potion_utterance,
            refusal_detail: None,
        }
    }

    async fn item_use(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: UseSource,
        handle: Option<NonZeroU64>,
        utterance: &mut Option<oteryn_protocol_oteryn::world_object::PotionUtterance>,
    ) -> Result<UseDisposition, UseDisposition> {
        use oteryn_protocol_oteryn::world_object::PotionUtterance;
        let fence = command.item_fence.ok_or(UseDisposition::Rejected)?;
        let session = command.game_session_id;
        if fence.game_session_id != session {
            return Err(UseDisposition::Rejected);
        }
        if !super::hireling::resolve_pending_lamp(self, actor, session).await {
            return Err(UseDisposition::Rejected);
        }
        if let Some(result) =
            Box::pin(rotten_essence::use_essence(self, actor, command, &source)).await
        {
            return result;
        }
        // Bind the exact ingress before resolving live inventory. A replay after return/relog
        // answers from its record without selecting a different lamp or using a new tile.
        if matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) {
            use crate::durability::house_hireling::HirelingLampInput;
            let input = match &source {
                UseSource::Handle(ItemKey::Instance(id)) => {
                    Some(HirelingLampInput::ItemInstance(*id))
                }
                UseSource::Definition(wanted) => {
                    Some(HirelingLampInput::ItemDefinition(wanted.get()))
                }
                _ => None,
            };
            if let Some(input) = input {
                if let Some(disposition) = super::hireling::replay_lamp(self, actor, command, input)
                    .await
                    .map_err(|_| UseDisposition::Rejected)?
                {
                    return Ok(disposition);
                }
                if let Some(refused) = hireling_refusal(
                    &*self.states.spell_states.lock().await,
                    actor,
                    session,
                    command.command_id,
                ) {
                    return Err(refused);
                }
                let lamp = match &source {
                    UseSource::Handle(ItemKey::Instance(id)) => Some(*id),
                    UseSource::Definition(wanted) => {
                        let is_lamp = {
                            let runtime = self.runtime.lock().await;
                            super::item_ref_admission::pinned_index(
                                &runtime,
                                self.active_generation,
                            )
                            .and_then(|index| index.definition_at(*wanted))
                            .is_some_and(|(key, _)| {
                                key == crate::durability::house_hireling::HIRELING_LAMP_KEY
                            })
                        };
                        if is_lamp {
                            let mut owned = self
                                .root
                                .read_owned_hirelings(
                                    self.character,
                                    self.holder,
                                    fence,
                                    *self.channel_id.as_bytes(),
                                )
                                .await
                                .map_err(|_| UseDisposition::Rejected)?
                                .into_iter()
                                .filter(|h| h.position.is_none())
                                .filter_map(|h| h.lamp);
                            let first = owned.next();
                            if owned.next().is_some() {
                                return Err(UseDisposition::Rejected);
                            }
                            first
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                if let Some(lamp) = lamp
                    && self
                        .root
                        .hireling_lamp_identity(self.character, fence, lamp)
                        .await
                        .map_err(|_| UseDisposition::Rejected)?
                        .is_some()
                {
                    return super::hireling::use_lamp(self, actor, command, lamp, input)
                        .await
                        .ok_or(UseDisposition::Rejected);
                }
            }
        }
        if let Some(result) = gourmet::use_gourmet(self, actor, command, &source).await {
            return result;
        }
        if matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) && self.is_house_stone(actor, session, fence, &source).await
        {
            return Err(self.refuse_stone(session));
        }
        // Lock order (SPELL-LOCK-2 §1.2): the lane before any Channel guard, held through the
        // item commit and its effect, so no spell stages or commits a successor of this actor's
        // state meanwhile. `None` is retryable with no side effect while the lane is fenced.
        let permit = self
            .optional_spell_lane_permit()
            .await
            .ok_or(UseDisposition::Rejected)?;
        let wire_binding = handle
            .map(stamina_handle_binding)
            .or_else(|| source.stamina_wire_binding());
        let pending = {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            // A pending spell commit or a durable spell reserving this actor's
            // state refuses the use before anything is burned.
            if states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, session)
                || super::item_ref_admission::pinned_index(&runtime, self.active_generation)
                    .is_none()
            {
                return Err(UseDisposition::Rejected);
            }
            states
                .item_uses
                .gate(&runtime, actor, session)
                .ok_or(UseDisposition::Rejected)?
                .stamina_pending
                .clone()
        };
        if let Some(pending) = pending {
            let same_command = pending.request.command_id == command.command_id;
            super::use_admission::forget_use_inventory();
            if same_command
                && !matches!(pending.request.kind,
                ItemUseKind::StaminaExtension { wire_binding: expected, .. } if wire_binding == Some(expected))
            {
                return Err(UseDisposition::Rejected);
            }
            let result = self
                .finish_stamina_extension(actor, fence, *pending)
                .await?;
            if same_command {
                return Ok(result);
            }
        }
        if let Some(binding) = wire_binding
            && !super::use_admission::is_fresh(command)
            && self
                .root
                .replay_stamina_extension(
                    self.character,
                    self.holder,
                    fence,
                    command.command_id,
                    binding,
                )
                .await
                .map_err(|_| UseDisposition::Rejected)?
        {
            return Ok(UseDisposition::Committed);
        }
        {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            let gate = states
                .item_uses
                .gate(&runtime, actor, session)
                .ok_or(UseDisposition::Rejected)?;
            if gate.last.is_some_and(|(id, _)| id == command.command_id) {
                *utterance = gate.last_utterance;
            }
            gate.admit(command.command_id, self.owner_ms())?;
        }
        let native = self
            .active_generation
            .and_then(ActiveGeneration::native_gameplay)
            .ok_or(UseDisposition::Rejected)?;
        let crystal_request = if let UseSource::Definition(wanted) = &source
            && native
                .item_index()
                .and_then(|index| index.definition_at(*wanted))
                .is_some_and(|(key, _)| {
                    key == crate::durability::consume_transform::CRYSTAL_PACKAGE
                }) {
            use oteryn_protocol_oteryn::world_object::{
                UseIntent, UseTarget, encode_item_use_intent,
            };
            let intent = UseIntent {
                target: UseTarget::ItemByDefinition(*wanted),
                use_with: None,
                use_with_map_item: None,
                use_with_position: None,
            };
            let request = crate::durability::consume_transform::ConsumeTransformRequest {
                command: crate::foundation::CommandRef::new(
                    session,
                    crate::foundation::CommandId::new(command.command_id)
                        .map_err(|_| UseDisposition::Rejected)?,
                ),
                source: [0; 16],
                target: None,
                intent: encode_item_use_intent(&intent).map_err(|_| UseDisposition::Rejected)?,
            };
            self.mark_use_receipt(
                command,
                Some(super::session_ingress::UseReceipt::CrystalPackage),
            );
            let receipt = self
                .root
                .unpack_crystal(
                    ConsumeTransformFences {
                        permit: &permit,
                        recovery: self.character,
                        node: self.holder,
                        item: fence,
                    },
                    request.clone(),
                    native,
                    &super::item_ref_admission::NativeItemWeights(native),
                    true,
                )
                .await
                .map_err(|_| {
                    self.mark_use_receipt(command, None);
                    super::command_write::record_read_failed();
                    UseDisposition::Rejected
                })?;
            if let Some(receipt) = receipt {
                self.record_crystal_outcome(command, receipt.disposition);
                return Ok(receipt.disposition);
            }
            self.mark_use_receipt(command, None);
            Some(request)
        } else {
            None
        };
        // A busy holder is waited out without the Channel spell lane; the lane
        // is retaken and this actor requalified before the read is retried.
        let mut lane = Some(permit);
        let inventory = self
            .read_use_inventory(fence, async |retake| {
                if !retake {
                    lane = None;
                    return true;
                }
                lane = self.optional_spell_lane_permit().await;
                if lane.is_none() {
                    return false;
                }
                let runtime = self.runtime.lock().await;
                let states = self.states.spell_states.lock().await;
                !states.is_dead(actor) && states.spell_idle(&runtime, actor, session)
            })
            .await
            .map_err(|_| {
                super::command_write::record_read_failed();
                UseDisposition::Rejected
            })?;
        let mut permit = lane.ok_or(UseDisposition::Rejected)?;
        let (source, equipped) = match source {
            UseSource::Handle(ItemKey::Instance(id)) => (id, false),
            UseSource::Handle(_) => return Err(UseDisposition::NothingToUse),
            UseSource::Definition(wanted) => {
                let runtime = self.runtime.lock().await;
                let index =
                    super::item_ref_admission::pinned_index(&runtime, self.active_generation)
                        .ok_or(UseDisposition::Rejected)?;
                let mut states = self.states.spell_states.lock().await;
                let gate = states
                    .item_uses
                    .gate(&runtime, actor, session)
                    .ok_or(UseDisposition::Rejected)?;
                let (key, revision) = index
                    .definition_at(wanted)
                    .ok_or(UseDisposition::NothingToUse)?;
                let definition = TypedDefinitionRef {
                    family: "Item".to_owned(),
                    production_key: key.to_owned(),
                    revision_ref: revision.to_owned(),
                };
                inventory
                    .first_use_source(&definition, &gate.unspendable)
                    .map(|(item, equipped)| (item.item_instance_id, equipped))
                    .map_err(|refusal| match refusal {
                        HotkeyRefusal::NothingFound | HotkeyRefusal::EquipmentSource => {
                            UseDisposition::NothingToUse
                        }
                        HotkeyRefusal::BoundExceeded => UseDisposition::Rejected,
                    })?
            }
        };
        if !self.states.player_trades.physical(session, Some(source)) {
            return Err(UseDisposition::Rejected);
        }
        if let Some(mut request) = crystal_request {
            if equipped {
                return Err(UseDisposition::NothingToUse);
            }
            request.source = source;
            self.mark_use_receipt(
                command,
                Some(super::session_ingress::UseReceipt::CrystalPackage),
            );
            let content = super::item_ref_admission::NativeItemWeights(native)
                .with_suspended_imbuements(self, None);
            let write = self.root.unpack_crystal(
                ConsumeTransformFences {
                    permit: &permit,
                    recovery: self.character,
                    node: self.holder,
                    item: fence,
                },
                request,
                native,
                &content,
                false,
            );
            let result = self
                .crystal_write_result(command, write)
                .await
                .map_err(|()| UseDisposition::Rejected)?;
            let disposition =
                result.map_or(UseDisposition::Rejected, |receipt| receipt.disposition);
            self.record_crystal_outcome(command, disposition);
            return Ok(disposition);
        }
        let entry = inventory
            .backpack
            .iter()
            .flat_map(|bag| &bag.entries)
            .chain(inventory.nested.iter().map(|(_, entry)| entry))
            .find(|entry| entry.item.item_instance_id == source);
        let item = if equipped {
            inventory
                .equipment
                .iter()
                .find(|item| item.item_instance_id == source)
        } else {
            entry.map(|entry| &entry.item)
        }
        .ok_or(UseDisposition::StaleState)?;
        if item.definition.production_key
            == crate::durability::quest_state::adventurers_stone::STONE_KEY
        {
            // Travel re-proves a carried Stone, as the Temple Scroll does.
            entry.ok_or(UseDisposition::NothingToUse)?;
            return self
                .use_adventurers_stone(actor, command, fence, source)
                .await;
        }
        if item.definition.production_key
            == crate::durability::item_use::temple_scroll::TEMPLE_SCROLL_KEY
        {
            let entry = entry.ok_or(UseDisposition::NothingToUse)?;
            return self
                .use_temple_scroll(actor, command, fence, &inventory, entry)
                .await;
        }
        if let Some(rule) = super::quest_callbacks::temporary_portal::CARRIED_PORTALS
            .iter()
            .find(|rule| rule.item == item.definition.production_key)
        {
            // A quest portal opens only from a carried item, as on the incoming port.
            entry.ok_or(UseDisposition::NothingToUse)?;
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            runtime
                .owner_fence()
                .map_err(|_| UseDisposition::Rejected)?;
            let lease = runtime
                .bound_attacker_lease(actor, session)
                .map_err(|_| UseDisposition::Rejected)?;
            if fence.game_session_id != session
                || fence.runtime_scope != actor.runtime_scope()
                || !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
                || fence.scope_ownership_generation != actor.scope_generation()
                || lease.character_id().as_bytes() != fence.character_id.as_bytes()
                || !lease.accepts_generation(fence.character_lease_generation)
                || !states.current_cooldown_transport(
                    actor,
                    session,
                    fence.connection_generation.get(),
                )
                || states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, session)
                || !self.states.player_trades.physical(session, Some(source))
            {
                return Err(UseDisposition::Rejected);
            }
            let at = runtime
                .read_actor_position(actor)
                .map_err(|_| UseDisposition::Rejected)?;
            let index = super::item_ref_admission::pinned_index(&runtime, self.active_generation)
                .ok_or(UseDisposition::Rejected)?;
            let definition = &item.definition;
            if index
                .definition_ref(
                    &definition.family,
                    &definition.production_key,
                    &definition.revision_ref,
                )
                .is_none()
            {
                return Err(UseDisposition::Rejected);
            }
            let gate = states
                .item_uses
                .gate(&runtime, actor, session)
                .ok_or(UseDisposition::Rejected)?;
            if let Some((id, result)) = gate.last
                && id == command.command_id
            {
                return Ok(result);
            }
            if gate.in_flight_since_ms.is_some() || gate.unspendable.contains(&source) {
                return Err(UseDisposition::Rejected);
            }
            let disposition = rule.open(&self.quests(), index, session, at.position());
            gate.settle(command.command_id, disposition, &[]);
            if disposition == UseDisposition::Committed {
                states.owner_wake.notify_one();
            }
            return Ok(disposition);
        }
        if let Some(result) = self.carried_portal(actor, command, source, item).await {
            return result;
        }
        let record = record(native, &item.definition);
        if let Some(potion) =
            oteryn_gameplay_progression::condition_potions::PotionCondition::from_key(
                &item.definition.production_key,
            )
        {
            let result = self
                .use_condition_potion(
                    &mut permit,
                    actor,
                    command,
                    fence,
                    native,
                    &inventory,
                    item,
                    equipped,
                    record.ok_or(UseDisposition::NothingToUse)?,
                    potion,
                )
                .await;
            if result == Ok(UseDisposition::Committed) {
                *utterance = Some(condition_potions::utterance(potion));
            }
            return result;
        }
        let sourced_food = crystal_food(&item.definition);
        if sourced_food.is_none()
            && let Some(record) = record
            && let ReferenceItemField::Known(_) = &record.semantics.fluid
        {
            if equipped {
                return Err(UseDisposition::NothingToUse);
            }
            let change = ItemFluidChange {
                item_instance_id: source,
                definition: item.definition.clone(),
                fluid_before: inventory.fluids.get(&source).copied().unwrap_or(0),
                fluid_after: 0,
            };
            return self.drink(permit, actor, &command, fence, change).await;
        }
        let consumption = record.map(|record| &record.semantics.consumption);
        let concoction = (item.definition.family == "Item")
            .then(|| Concoction::from_production_key(&item.definition.production_key))
            .flatten();
        let (kind, mut effect, flask) = match (sourced_food, consumption) {
            _ if concoction == Some(Concoction::StaminaExtension) => {
                let binding = wire_binding.ok_or(UseDisposition::NothingToUse)?;
                if !self
                    .flush_stamina_for_extension(actor, session, &permit)
                    .await
                {
                    return Err(UseDisposition::Rejected);
                }
                let states = self.states.spell_states.lock().await;
                let minutes_before = states
                    .stamina_extension_before(actor, session)
                    .ok_or(UseDisposition::StaleState)?;
                (
                    ItemUseKind::StaminaExtension {
                        wire_binding: binding,
                        minutes_before,
                    },
                    None,
                    ItemUseFlaskPlan::None,
                )
            }
            (Some(effect), _) => (ItemUseKind::Food, Some(effect), ItemUseFlaskPlan::None),
            _ if promotion_scroll::points(
                &item.definition.family,
                &item.definition.production_key,
            )
            .is_some() =>
            {
                (ItemUseKind::PromotionScroll, None, ItemUseFlaskPlan::None)
            }
            _ if is_premium_scroll(&item.definition.family, &item.definition.production_key) => {
                if !self.states.premium_scroll_grants_enabled {
                    return Err(UseDisposition::NotPossible);
                }
                (ItemUseKind::PremiumScroll, None, ItemUseFlaskPlan::None)
            }
            _ if item.definition.production_key
                == crate::durability::item_use::concoction::WEALTH_DUPLEX_KEY =>
            {
                (ItemUseKind::Concoction, None, ItemUseFlaskPlan::None)
            }
            (_, Some(ReferenceItemField::Known(ReferenceItemConsumption::Food(food))))
                if food.regeneration_seconds > 0 =>
            {
                let effect = Some(Effect::Food {
                    seconds: food.regeneration_seconds,
                    speech: None,
                });
                (ItemUseKind::Food, effect, ItemUseFlaskPlan::None)
            }
            (_, Some(ReferenceItemField::Known(ReferenceItemConsumption::Potion(potion)))) => {
                let flask = flask_plan(native, &inventory, item, &potion.empty_flask)?;
                let effect = Some(Effect::Potion {
                    restores: potion.restores.clone(),
                    percent: 100,
                });
                (ItemUseKind::Potion, effect, flask)
            }
            _ => return Err(UseDisposition::NothingToUse),
        };
        if equipped && !matches!(kind, ItemUseKind::Food | ItemUseKind::Potion) {
            return Err(UseDisposition::NothingToUse);
        }
        let reserved: Vec<[u8; 16]> = std::iter::once(source)
            .chain(match &flask {
                ItemUseFlaskPlan::Stack {
                    item_instance_id, ..
                }
                | ItemUseFlaskPlan::New {
                    item_instance_id, ..
                } => Some(*item_instance_id),
                ItemUseFlaskPlan::None | ItemUseFlaskPlan::Missing => None,
            })
            .collect();
        let ids = crate::operator_files::uuid_v7()
            .and_then(|transaction| Ok((transaction, crate::operator_files::uuid_v7()?)));
        let (Ok((transaction_id, event_id)), Ok(occurred_at_unix_ms)) = (ids, unix_ms()) else {
            return Err(UseDisposition::Rejected);
        };
        let request = ItemUseRequest {
            kind,
            command_id: command.command_id,
            content_revision: inventory.content_revision.clone(),
            ruleset_revision: inventory.ruleset_revision.clone(),
            sim_revision: entry_chest::SIM_REVISION.to_owned(),
            transaction_id,
            event_id,
            occurred_at_unix_ms,
            server_build_id: SERVER_BUILD_ID.to_owned(),
            source_item_instance_id: source,
            source_definition: item.definition.clone(),
            source_quantity_before: item.quantity,
            flask,
        };
        // PREPARE (§5): requirements before any reservation, then FULL, then the cooldown.
        {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            let state = (!states.is_dead(actor))
                .then(|| states.get(&runtime, actor, session))
                .flatten()
                .ok_or(UseDisposition::Rejected)?;
            if kind != ItemUseKind::PromotionScroll
                && record.is_some_and(|record| {
                    !requirements_met(&record.semantics.use_requirements, state.character_facts())
                })
            {
                return Err(UseDisposition::RequirementNotMet);
            }
            // Crystal checks fullness only when the actor already has an active food condition.
            if let Some(Effect::Food { seconds, .. }) = effect
                && eat_food(&mut state.clone(), seconds, self.owner_ms()).is_err()
            {
                return Err(UseDisposition::Full);
            }
            let gate = states.item_uses.gate(&runtime, actor, session);
            let gate = gate.ok_or(UseDisposition::Rejected)?;
            if reserved.iter().any(|id| gate.unspendable.contains(id)) {
                return Err(UseDisposition::StaleState);
            }
            gate.start(kind, self.owner_ms())?;
            if let ItemUseKind::StaminaExtension { .. } = kind {
                // The lane owner retries this exact plan if COMMIT is ambiguous or cancelled.
                gate.unspendable.push(source);
                let pending = RetainedStaminaExtension {
                    request,
                    wire: original_consumable_wire(command),
                };
                gate.stamina_pending = Some(Box::new(pending.clone()));
                drop(states);
                drop(runtime);
                return self.finish_stamina_extension(actor, fence, pending).await;
            }
            if kind == ItemUseKind::Concoction {
                gate.unspendable.extend_from_slice(&reserved);
            }
        }
        let analyser_supply =
            matches!(kind, ItemUseKind::Potion).then(|| request.source_definition.clone());
        // The two kinds that keep the receipt reservation of `UseReceipt::PromotionScroll`.
        let scroll = matches!(
            kind,
            ItemUseKind::PromotionScroll | ItemUseKind::PremiumScroll
        );
        let wealth = kind == ItemUseKind::Concoction;
        let wire = if wealth {
            self.retain_consumable(
                command,
                fence,
                ConsumableReceipt::WealthDuplex(request.clone()),
            );
            original_consumable_wire(command)
        } else {
            Vec::new()
        };
        if !wealth && !scroll {
            self.retain_consumable(
                command,
                fence,
                ConsumableReceipt::ItemUse(request.clone(), effect.clone(), equipped),
            );
        }
        let reconcile_wire = wire.clone();
        let wealth_request = wealth.then(|| request.clone());
        if scroll {
            self.mark_use_receipt(
                command,
                Some(super::session_ingress::UseReceipt::PromotionScroll(
                    PromotionScrollReceiptKey {
                        transaction_id: request.transaction_id,
                        source,
                    },
                )),
            );
        }
        let commit = async {
            if kind == ItemUseKind::PremiumScroll {
                let outcome = self
                    .root
                    .use_premium_scroll(self.character, self.holder, fence, request)
                    .await?;
                let (disposition, written, refusal) = premium_scroll::answer(outcome);
                if let Some(text) = refusal {
                    self.states.chat.push_quest_feedback(session, text);
                }
                return Ok((disposition, written));
            }
            if scroll {
                let redeem =
                    self.root
                        .redeem_promotion_scroll(self.character, self.holder, fence, request);
                #[cfg(test)]
                let redeem = async {
                    use std::sync::{
                        Arc,
                        atomic::{AtomicBool, Ordering},
                    };
                    if INTERRUPT_PROMOTION_SCROLL_COMMIT.replace(false) {
                        let armed = Arc::new(AtomicBool::new(true));
                        let outcome = crate::durability::with_commit_transport_loss(
                            Arc::clone(&armed),
                            redeem,
                        )
                        .await;
                        assert!(!armed.load(Ordering::Acquire), "scroll reached COMMIT");
                        return outcome;
                    }
                    redeem.await
                };
                let outcome = redeem.await?;
                #[cfg(test)]
                if outcome == PromotionScrollOutcome::Redeemed
                    && LOSE_PROMOTION_SCROLL_ACK.replace(false)
                {
                    return Err(ItemUseError::Unavailable(
                        crate::durability::DurabilityError::CommitOutcomeUnknown,
                    ));
                }
                return Ok(match outcome {
                    PromotionScrollOutcome::Redeemed => (UseDisposition::Committed, true),
                    PromotionScrollOutcome::AlreadyCommitted => (UseDisposition::Committed, false),
                    PromotionScrollOutcome::LevelRequired => {
                        (UseDisposition::RequirementNotMet, false)
                    }
                    PromotionScrollOutcome::AlreadyUsed => {
                        self.states
                            .chat
                            .push_quest_feedback(session, &PROMOTION_SCROLL.used);
                        (UseDisposition::NotPossible, false)
                    }
                });
            }
            // A refused checkout issued nothing: the same prepared plan waits for the holder.
            let retry = super::AdmissionRetryBudget::for_command(self.root);
            super::item_craft::retry_item_use_holder(&retry, async || {
                self.root
                    .commit_item_use_from(
                        self.character,
                        self.holder,
                        fence,
                        request.clone(),
                        wire.clone(),
                        equipped,
                    )
                    .await
            })
            .await
            .map(|outcome| {
                (
                    UseDisposition::Committed,
                    matches!(outcome, ItemUseOutcome::Written { .. }),
                )
            })
        };
        #[cfg(test)]
        let commit = async {
            if STALL_NEXT_CONSUMABLE_ACK.replace(false) {
                return crate::durability::with_stalled_commit_response(commit)
                    .await
                    .0;
            }
            commit.await
        };
        #[cfg(test)]
        let commit = super::command_write::test_use_writer(commit);
        // Let the writer classify COMMIT before consulting its receipt.
        let written = commit.await;
        let (disposition, known_commit, ambiguous) = match written {
            Ok((disposition, written)) => (disposition, written, false),
            Err(ItemUseError::StaleState) => (UseDisposition::StaleState, false, false),
            Err(ItemUseError::Cooldown) => (UseDisposition::Exhausted, false, false),
            Err(ref error) if !drome_cube::item_use_commit_unknown(error) => {
                if let ItemUseError::Unavailable(error) = error {
                    super::command_write::record_use_error(error);
                }
                (UseDisposition::Rejected, false, false)
            }
            Err(ItemUseError::Unavailable(_)) => {
                if let Some(request) = wealth_request {
                    // An uncertain COMMIT can retire the holder. Its replacement
                    // must be awaited outside the spell lane.
                    drop(permit);
                    let retry = super::AdmissionRetryBudget::for_command(self.root);
                    let receipt = super::item_craft::retry_item_use_holder(&retry, async || {
                        self.root
                            .read_wealth_duplex_receipt(
                                self.character,
                                fence,
                                request.clone(),
                                reconcile_wire.clone(),
                            )
                            .await
                    })
                    .await;
                    #[cfg(test)]
                    let receipt = fail_consumable_lookup(receipt);
                    match ConsumableSettlement::from(receipt) {
                        ConsumableSettlement::Committed => (UseDisposition::Committed, true, false),
                        ConsumableSettlement::NotCommitted => {
                            (UseDisposition::Rejected, false, false)
                        }
                        ConsumableSettlement::IssuedUnknown => {
                            // The serve loop closes with the retained USE still pending.
                            super::command_write::record_unresolved();
                            return Err(UseDisposition::Rejected);
                        }
                    }
                } else {
                    (UseDisposition::Rejected, false, true)
                }
            }
            Err(_) => (UseDisposition::Rejected, false, false),
        };
        if ambiguous {
            super::command_write::record_unresolved();
        }
        if ambiguous {
            // The live routes leave this command outstanding. Resume probes the
            // original transaction, even after the source handle has retired.
            return Err(UseDisposition::Rejected);
        }
        let vintage_bonus = known_commit
            && kind == ItemUseKind::Potion
            && self
                .root
                .vintage_potion_bonus(self.world_id)
                .await
                .unwrap_or(false);
        if known_commit
            && let Some(Effect::Potion { percent, .. }) = &mut effect
            && self
                .root
                .colours_potion_bonus(fence.runtime_scope.world_id(), occurred_at_unix_ms)
                .await
                .unwrap_or(false)
        {
            *percent = 110;
        }
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if known_commit {
            if let Some(definition) = &analyser_supply {
                states.analyser.supply(actor, session, definition, 1);
            }
            if let Some(effect) = &effect {
                apply_effect(
                    &runtime,
                    &mut states,
                    actor,
                    session,
                    command.command_id,
                    (effect, vintage_bonus),
                    self.owner_ms(),
                );
            }
            if let Some(Effect::Food {
                speech: Some(speech),
                ..
            }) = effect
                && !states.is_dead(actor)
            {
                self.states
                    .chat
                    .publish_quest_speech(&runtime, actor, session, speech);
            }
            if kind == ItemUseKind::PromotionScroll {
                self.states
                    .chat
                    .push_quest_feedback(session, &PROMOTION_SCROLL.success);
            }
            if kind == ItemUseKind::PremiumScroll {
                self.states
                    .chat
                    .push_quest_feedback(session, premium_scroll::ACTIVATED);
                if let Ok(at) = runtime.read_actor_position(actor) {
                    states.sounds.record_item_effect(
                        &runtime,
                        actor,
                        at.position(),
                        super::character_home_town::TELEPORT_EFFECT,
                        false,
                    );
                }
            }
        }
        if disposition == UseDisposition::Committed && matches!(kind, ItemUseKind::Potion) {
            *utterance = Some(PotionUtterance::Restore);
        }
        if let Some(gate) = states.item_uses.gate(&runtime, actor, session) {
            if wealth {
                gate.settle_consumable(command.command_id, disposition, &reserved);
            } else {
                gate.settle(
                    command.command_id,
                    disposition,
                    if ambiguous { &reserved } else { &[] },
                );
            }
            gate.last_utterance = *utterance;
        }
        if !scroll {
            self.complete_consumable(command, disposition);
        }
        if scroll {
            // Publish the proven result only after releasing the gate. A cancellation
            // before this point leaves the pending receipt available for resume.
            if disposition == UseDisposition::Committed {
                if let Ok(id) = crate::foundation::CommandId::new(command.command_id) {
                    let reference = crate::foundation::CommandRef::new(session, id);
                    self.states
                        .command_ingress
                        .complete_item_use(reference, disposition);
                }
            } else {
                self.mark_use_receipt(command, None);
            }
        }
        Ok(disposition)
    }

    /// A carried temporary portal (`quest_callbacks::temporary_portal`) opens at the user.
    async fn carried_portal(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: [u8; 16],
        item: &InventoryItem,
    ) -> Option<Result<UseDisposition, UseDisposition>> {
        let rule = super::quest_callbacks::temporary_portal::CARRIED_PORTALS
            .iter()
            .find(|rule| rule.item == item.definition.production_key)?;
        let fence = match command.item_fence {
            Some(fence) => fence,
            None => return Some(Err(UseDisposition::Rejected)),
        };
        let session = command.game_session_id;
        let result: Result<UseDisposition, UseDisposition> = async {
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            runtime
                .owner_fence()
                .map_err(|_| UseDisposition::Rejected)?;
            let lease = runtime
                .bound_attacker_lease(actor, session)
                .map_err(|_| UseDisposition::Rejected)?;
            if fence.game_session_id != session
                || fence.runtime_scope != actor.runtime_scope()
                || !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
                || fence.scope_ownership_generation != actor.scope_generation()
                || lease.character_id().as_bytes() != fence.character_id.as_bytes()
                || !lease.accepts_generation(fence.character_lease_generation)
                || !states.current_cooldown_transport(
                    actor,
                    session,
                    fence.connection_generation.get(),
                )
                || states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, session)
                || !self.states.player_trades.physical(session, Some(source))
            {
                return Err(UseDisposition::Rejected);
            }
            let at = runtime
                .read_actor_position(actor)
                .map_err(|_| UseDisposition::Rejected)?;
            let index = super::item_ref_admission::pinned_index(&runtime, self.active_generation)
                .ok_or(UseDisposition::Rejected)?;
            let definition = &item.definition;
            if index
                .definition_ref(
                    &definition.family,
                    &definition.production_key,
                    &definition.revision_ref,
                )
                .is_none()
            {
                return Err(UseDisposition::Rejected);
            }
            let gate = states
                .item_uses
                .gate(&runtime, actor, session)
                .ok_or(UseDisposition::Rejected)?;
            if let Some((id, result)) = gate.last
                && id == command.command_id
            {
                return Ok(result);
            }
            if gate.in_flight_since_ms.is_some() || gate.unspendable.contains(&source) {
                return Err(UseDisposition::Rejected);
            }
            let disposition = rule.open(&self.quests(), index, session, at.position());
            gate.settle(command.command_id, disposition, &[]);
            if disposition == UseDisposition::Committed {
                states.owner_wake.notify_one();
            }
            Ok(disposition)
        }
        .await;
        Some(result)
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    async fn drink(
        &self,
        permit: SpellLanePermit,
        actor: ExactActorRef,
        command: &UseCommand,
        fence: CurrentCharacterItemFence,
        change: ItemFluidChange,
    ) -> Result<UseDisposition, UseDisposition> {
        self.items()
            .drink(permit, actor, command, fence, change)
            .await
    }

    pub(super) async fn pour_fluid(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: ItemKey,
        target: ItemKey,
    ) -> Option<UseOutcome> {
        self.items()
            .pour_fluid(actor, command, source, target)
            .await
    }

    pub(super) async fn use_fluid_map(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: ItemKey,
        target: oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> Option<UseOutcome> {
        self.items()
            .use_fluid_map(actor, command, source, target)
            .await
    }

    pub(super) async fn settle_pending_stamina_extension(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.items()
            .settle_pending_stamina_extension(actor, session)
            .await
    }

    async fn finish_stamina_extension(
        &self,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
        pending: RetainedStaminaExtension,
    ) -> Result<UseDisposition, UseDisposition> {
        self.items()
            .finish_stamina_extension(actor, fence, pending)
            .await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod fluid_map_tests {
    use super::*;

    #[test]
    fn consumable_commit_uncertainty_includes_holder_return_failure() {
        use crate::durability::DurabilityError;

        for error in [
            DurabilityError::CommitOutcomeUnknown,
            DurabilityError::RootPassDeadlineExceeded,
            DurabilityError::RootTaskFailed,
            DurabilityError::InvalidStoredState,
        ] {
            assert!(drome_cube::item_use_commit_unknown(
                &ItemUseError::Unavailable(error)
            ));
        }
        for error in [
            DurabilityError::Unavailable,
            DurabilityError::CommitRejected,
            DurabilityError::CommitTransactionTimeout,
        ] {
            assert!(!drome_cube::item_use_commit_unknown(
                &ItemUseError::Unavailable(error)
            ));
        }
    }

    #[test]
    fn srv9b_native_fluid_namespace_matches_shop_craft_and_drinking() {
        assert!(drink_restore(7).is_none(), "oil cannot restore mana");
        assert!(matches!(
            drink_restore(10),
            Some(ReferencePotionRestore {
                resource: ReferenceRestoreResource::Mana,
                min: 50,
                max: 150,
            })
        ));
        assert!(matches!(
            drink_restore(11),
            Some(ReferencePotionRestore {
                resource: ReferenceRestoreResource::Health,
                min: 60,
                max: 60,
            })
        ));
        for (source, subtype) in [
            (2098, 6),
            (2522, 12),
            (2521, 2),
            (391, 4),
            (4848, 13),
            (2520, 3),
        ] {
            assert_eq!(fluid_source_subtype(source), Some(subtype));
        }
    }

    #[test]
    fn fluid_map_use_refuses_distant_and_other_floor_targets() {
        assert!(fluid_map_target_in_range(10, 10, 7, 10, 10, 7));
        assert!(!fluid_map_target_in_range(10, 10, 7, 12, 10, 7));
        assert!(!fluid_map_target_in_range(10, 10, 7, 10, 10, 8));
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// A plain food or potion directly in the main backpack has its own writer and
    /// custody check, so no unrelated event, quest or cosmetic receipt is read first.
    pub(super) async fn use_backpack_consumable_impl(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
        definition: NonZeroU32,
        handle: NonZeroU64,
    ) -> Option<UseOutcome> {
        let native = self.active_generation?.native_gameplay()?;
        let plain = {
            let runtime = self.runtime.lock().await;
            let (key, revision) =
                super::item_ref_admission::pinned_index(&runtime, self.active_generation)?
                    .definition_at(definition)?;
            !crate::durability::item_use::gourmet::is_gourmet_key(key)
                && Concoction::from_production_key(key).is_none()
                && promotion_scroll::points("Item", key).is_none()
                && !is_premium_scroll("Item", key)
                && native.item_policy(key, revision).is_some_and(|policy| {
                    match &policy.record().semantics.consumption {
                        ReferenceItemField::Known(ReferenceItemConsumption::Food(food)) => {
                            food.regeneration_seconds > 0
                        }
                        ReferenceItemField::Known(ReferenceItemConsumption::Potion(_)) => true,
                        _ => false,
                    }
                })
        };
        if !plain {
            return None;
        }
        Some(
            self.use_carried_item(actor, command, UseSource::Handle(item), Some(handle))
                .await,
        )
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::content::ReferenceUseEnforcementMode;

    fn limit(id: &str) -> u64 {
        let registry: serde_json::Value =
            serde_json::from_str(oteryn_protocol_oteryn::RESOURCE_LIMITS_REGISTRY_JSON)
                .expect("registry");
        let entries = registry["entries"].as_array().expect("entries");
        let entry = entries.iter().find(|entry| entry["id"] == id).expect(id);
        entry["hard_maximum"].as_u64().expect("hard maximum")
    }

    #[test]
    fn drinking_restores_only_mana_and_life_fluid() {
        let restore = |fluid| drink_restore(fluid).map(|r| (r.resource, r.min, r.max));
        for fluid in 0..=20 {
            let expected = match fluid {
                10 => Some((ReferenceRestoreResource::Mana, 50, 150)),
                11 => Some((ReferenceRestoreResource::Health, 60, 60)),
                _ => None,
            };
            assert_eq!(restore(fluid), expected, "modern fluid subtype {fluid}");
        }
        let mut gate = ItemUseGate::default();
        assert_eq!(gate.start_drink(10), Ok(()));
        assert_eq!(gate.start_drink(11), Err(UseDisposition::Exhausted));
        gate.settle(1, UseDisposition::Committed, &[]);
        assert_eq!(gate.start_drink(12), Ok(()));
    }

    #[test]
    fn the_limits_match_their_registered_rows() {
        assert_eq!(
            limit("ITEMUSE0-RL-01"),
            ITEMUSE0_RL_01_USES_PER_SECOND as u64
        );
        assert_eq!(limit("ITEMUSE0-RL-04"), ITEMUSE0_RL_04_AMBIGUOUS_MS);
        assert_eq!(
            limit("BAGS0-RL-07"),
            oteryn_gameplay_items::hotkey_search::HOTKEY_ITEMS_MAX as u64
        );
    }

    #[test]
    fn rl_01_admits_five_uses_per_second_and_the_sixth_is_exhausted() {
        let mut gate = ItemUseGate::default();
        for command in 1..=5 {
            assert_eq!(gate.admit(command, 100 + command), Ok(()));
        }
        assert_eq!(gate.admit(6, 999), Err(UseDisposition::Exhausted));
        assert_eq!(gate.admit(7, 1_100), Err(UseDisposition::Exhausted));
        assert_eq!(gate.admit(8, 1_101), Ok(()));
    }

    #[test]
    fn cooldowns_start_at_prepare_and_survive_a_failed_commit() {
        let mut gate = ItemUseGate::default();
        assert_eq!(gate.start(ItemUseKind::Potion, 0), Ok(()));
        gate.settle(1, UseDisposition::StaleState, &[]);
        assert_eq!(
            gate.start(ItemUseKind::Potion, 999),
            Err(UseDisposition::Exhausted)
        );
        // Food has its own cooldown.
        assert_eq!(gate.start(ItemUseKind::Food, 999), Ok(()));
        gate.settle(2, UseDisposition::Committed, &[]);
        assert_eq!(
            gate.start(ItemUseKind::Food, 1_198),
            Err(UseDisposition::Exhausted)
        );
        assert_eq!(gate.start(ItemUseKind::Potion, 1_000), Ok(()));
        gate.settle(3, UseDisposition::Committed, &[]);
        assert_eq!(gate.start(ItemUseKind::Food, 1_199), Ok(()));
    }

    #[test]
    fn house_handoff_keeps_use_deadlines_and_rate_but_not_the_old_command_memo() {
        let (_, actor, source) = super::super::actor_spell::tests::runtime_with_player(144);
        let destination =
            GameSessionId::decode(&[0, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 199])
                .expect("destination");
        let mut gate = ItemUseGate::default();
        assert_eq!(gate.admit(7, 10), Ok(()));
        assert_eq!(gate.start(ItemUseKind::Potion, 10), Ok(()));
        gate.settle(7, UseDisposition::Committed, &[]);
        let mut gates = ItemUseGates(vec![(actor, source, gate)]);
        assert!(gates.house_transfer_ready(actor, source, destination));
        gates.move_house(actor, source, destination);
        assert_eq!(gates.0[0].1, destination);
        let gate = &mut gates.0[0].2;
        // A real new GameSession may reuse command7, but cannot escape the
        // original source's cooldown or per-actor rate window.
        assert_eq!(gate.admit(7, 20), Ok(()));
        assert_eq!(
            gate.start(ItemUseKind::Potion, 20),
            Err(UseDisposition::Exhausted)
        );
        for command in 8..=10 {
            assert_eq!(gate.admit(command, 20), Ok(()));
        }
        assert_eq!(gate.admit(11, 20), Err(UseDisposition::Exhausted));
        assert_eq!(
            gate.start(ItemUseKind::Potion, 1_009),
            Err(UseDisposition::Exhausted)
        );
        assert_eq!(gate.start(ItemUseKind::Potion, 1_010), Ok(()));
        assert!(
            !gates.house_transfer_ready(actor, destination, source),
            "an unresolved physical use cannot change its original authority"
        );
    }

    #[test]
    fn one_use_is_in_flight_and_an_ambiguous_commit_holds_it_for_rl_04() {
        let mut gate = ItemUseGate::default();
        assert_eq!(gate.admit(1, 0), Ok(()));
        assert_eq!(gate.start(ItemUseKind::Food, 0), Ok(()));
        assert_eq!(
            gate.start(ItemUseKind::Potion, 0),
            Err(UseDisposition::Exhausted)
        );
        assert_eq!(gate.admit(2, 10), Err(UseDisposition::Exhausted));
        gate.settle(1, UseDisposition::Rejected, &[[7; 16]]);
        assert_eq!(gate.unspendable, vec![[7; 16]]);
        assert_eq!(
            gate.admit(3, ITEMUSE0_RL_04_AMBIGUOUS_MS - 1),
            Err(UseDisposition::Exhausted)
        );
        assert_eq!(gate.admit(4, ITEMUSE0_RL_04_AMBIGUOUS_MS), Ok(()));
        assert_eq!(gate.in_flight_since_ms, None);
        // A replay of the last decided command returns its result.
        assert_eq!(gate.admit(1, 5_000), Err(UseDisposition::Rejected));
    }

    fn facts(vocation: Vocation, level: u32) -> CharacterCastFacts {
        CharacterCastFacts {
            vocation,
            level,
            magic_level: 0,
            max_health: 150,
            max_mana: 50,
            max_soul: 100,
        }
    }

    #[test]
    fn requirements_enforce_what_content_knows() {
        let potion = ReferenceItemField::Known(ReferenceItemUseRequirements {
            min_level: ReferenceItemField::Known(50),
            min_magic_level: ReferenceItemField::Unknown,
            vocations: ReferenceItemField::Known(vec![
                ReferenceBaseVocation::Druid,
                ReferenceBaseVocation::Sorcerer,
            ]),
            enforcement_mode: ReferenceUseEnforcementMode::OnUse,
        });
        assert!(requirements_met(&potion, facts(Vocation::ElderDruid, 50)));
        assert!(!requirements_met(
            &potion,
            facts(Vocation::MasterSorcerer, 49)
        ));
        assert!(!requirements_met(&potion, facts(Vocation::EliteKnight, 80)));
        assert!(requirements_met(
            &ReferenceItemField::Unknown,
            facts(Vocation::Monk, 1)
        ));
        assert!(!requirements_met(
            &ReferenceItemField::Conflict,
            facts(Vocation::Monk, 1)
        ));
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_use_crystal_parity_tests.rs"]
mod crystal_parity_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_use_healing_parity_tests.rs"]
mod healing_parity_tests;

#[cfg(test)]
#[allow(clippy::expect_used)]
pub(super) mod item_use_postgres_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod action_bar_cooldown_tests {
    use super::*;
    #[test]
    fn action_bar_read_preserves_prepare_in_flight_rate_and_expiry() -> Result<(), &'static str> {
        let (runtime, actor, session) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(0x7b);
        let mut gates = ItemUseGates::default();
        {
            let gate = gates.gate(&runtime, actor, session).ok_or("gate")?;
            gate.admit(1, 0).map_err(|_| "admit")?;
            gate.start(ItemUseKind::Potion, 0).map_err(|_| "prepare")?;
        }
        assert_eq!(
            gates.cooldown_remaining(&runtime, actor, session, CooldownClass::Other, 500),
            Some(1500)
        );
        gates.gate(&runtime, actor, session).ok_or("gate")?.settle(
            1,
            UseDisposition::Committed,
            &[],
        );
        assert_eq!(
            gates.cooldown_remaining(&runtime, actor, session, CooldownClass::Potion, 500),
            Some(500)
        );
        for command in 2..=5 {
            gates
                .gate(&runtime, actor, session)
                .ok_or("gate")?
                .admit(command, 100 + command)
                .map_err(|_| "rate")?;
        }
        assert_eq!(
            gates.cooldown_remaining(&runtime, actor, session, CooldownClass::Food, 105),
            Some(895)
        );
        assert_eq!(
            gates.cooldown_remaining(&runtime, actor, session, CooldownClass::Other, 1105),
            Some(0)
        );
        Ok(())
    }
}
