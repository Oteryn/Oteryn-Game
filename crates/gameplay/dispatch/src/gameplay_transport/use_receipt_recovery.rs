//! Reconcile a disconnected USE through its original ledger entry before opening a stream.
use super::connection::{AdmittedSession, UseCommand};
use super::item_ref_admission::NativeItemWeights;
use super::session_ingress::{TerrainQuestController, UseReceipt};
use super::{AdmissionRetryBudget, ComposedFreshAdmission};
use crate::durability::consume_transform::{ConsumeTransformFences, ConsumeTransformRequest};
use crate::durability::item_craft::{ItemCraftRequest, MapHarvestRequest};
use crate::foundation::{CommandId, CommandRef};
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, decode_use_intent_target, encode_item_use_intent,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn finish_recovered_terrain_use(&self, admitted: &AdmittedSession) {
        let (Some(actor), Some(fence)) = (admitted.runtime_actor, admitted.item_fence) else {
            return;
        };
        let session = admitted.game_session_id;
        let ingress = &self.states.command_ingress;
        if ingress.recovered_terrain_quest(session).is_none() {
            return;
        }
        // Receipt recovery runs while control is lost. Keep the restored controller's
        // fence for the owner cadence if the immediate retry window expires.
        let controller = TerrainQuestController { actor, fence };
        let applied = AdmissionRetryBudget::for_command(self.root)
            .retry_until(async || {
                if self.retry_recovered_terrain_use(controller).await {
                    return true;
                }
                self.refresh_quest_session(session, false).await;
                false
            })
            .await;
        if !applied {
            ingress.set_terrain_quest_controller(controller);
        }
    }

    pub(super) async fn retry_recovered_terrain_use(
        &self,
        controller: TerrainQuestController,
    ) -> bool {
        let session = controller.fence.game_session_id;
        let ingress = &self.states.command_ingress;
        while let Some(ordinal) = ingress.recovered_terrain_quest(session) {
            let command = UseCommand {
                game_session_id: session,
                command_id: ordinal.get(),
                item_fence: Some(controller.fence),
            };
            if !super::quest_terrain_uses::after_tool(self, controller.actor, command).await {
                return false;
            }
            ingress.clear_recovered_terrain_quest(CommandRef::new(session, ordinal));
        }
        true
    }

    pub(super) fn mark_use_receipt(&self, command: UseCommand, receipt: Option<UseReceipt>) {
        if let Ok(id) = CommandId::new(command.command_id) {
            self.states
                .command_ingress
                .set_use_receipt(CommandRef::new(command.game_session_id, id), receipt);
        }
    }

    pub(super) fn record_crystal_outcome(&self, command: UseCommand, disposition: UseDisposition) {
        self.mark_use_receipt(command, Some(UseReceipt::CrystalOutcome(disposition)));
    }

    /// The lost entry carries the original scope. Receipt probes do not need
    /// a live item handle and cannot start a new write or grant control.
    pub(super) async fn recover_pending_use_receipt(&self, lost: &AdmittedSession) -> Option<()> {
        let ingress = &self.states.command_ingress;
        let Some((reference, wire, receipt)) = ingress.pending_use_receipt(lost.game_session_id)?
        else {
            return Some(());
        };
        let actor = lost.runtime_actor?;
        let fence = lost.item_fence?;
        let permit = self.spell_lane_permit().await?;
        if !ingress.pending_reconciliation(reference) {
            return Some(());
        }
        let intent =
            decode_use_intent_target(lost.continuity.selected_capabilities.as_slice(), &wire)
                .ok()?;
        let encoded = encode_item_use_intent(&intent).ok()?;
        let disposition = match &receipt {
            UseReceipt::Drome => {
                self.recover_drome_use(actor, fence, reference, &encoded)
                    .await?
            }
            UseReceipt::CrystalOutcome(disposition) => *disposition,
            UseReceipt::CrystalPackage => {
                let native = self.active_generation?.native_gameplay()?;
                self.root
                    .unpack_crystal(
                        ConsumeTransformFences {
                            permit: &permit,
                            recovery: self.character,
                            node: self.holder,
                            item: fence,
                        },
                        ConsumeTransformRequest {
                            command: reference,
                            source: [0; 16],
                            target: None,
                            intent: encoded,
                        },
                        native,
                        &NativeItemWeights(native),
                        true,
                    )
                    .await
                    .ok()?
                    .map_or(UseDisposition::Rejected, |result| result.disposition)
            }
            UseReceipt::Craft => {
                let native = self.active_generation?.native_gameplay()?;
                let weights = NativeItemWeights(native).for_admission(self);
                self.root
                    .craft_item(
                        &permit,
                        self.character,
                        self.holder,
                        fence,
                        ItemCraftRequest {
                            command: reference,
                            source: [0; 16],
                            tool: None,
                            ingredient: None,
                            station: None,
                            gathering: None,
                            enchanting: None,
                            intent: encoded,
                        },
                        native,
                        &weights,
                        true,
                    )
                    .await
                    .ok()?
                    .unwrap_or(UseDisposition::Rejected)
            }
            UseReceipt::House => {
                let state = self
                    .runtime
                    .lock()
                    .await
                    .house_actor_state(actor, reference.game_session_id())
                    .ok()?;
                let house = crate::durability::house_scope_handoff::HouseId::new(
                    fence.runtime_scope.world_id(),
                    &state.house,
                )?;
                let request = crate::durability::consume_transform::ConsumeTransformRequest {
                    command: reference,
                    intent: encoded,
                    source: [0; 16],
                    target: None,
                };
                if let Some(result) = self
                    .root
                    .replay_house_item_action(self.holder, fence, &house, &request)
                    .await
                    .ok()?
                {
                    self.finish_house_clue(actor, &request, &result)
                        .await
                        .ok()?;
                    result.disposition
                } else {
                    self.states
                        .spell_states
                        .lock()
                        .await
                        .pending_house_clues
                        .retain(|memo| memo.command != reference);
                    UseDisposition::Rejected
                }
            }
            UseReceipt::Harvest => {
                let native = self.active_generation?.native_gameplay()?;
                self.root
                    .harvest_map_item(
                        &permit,
                        self.character,
                        self.holder,
                        fence,
                        MapHarvestRequest {
                            command: reference,
                            intent: encoded,
                            operand: None,
                        },
                        native,
                        &NativeItemWeights(native),
                    )
                    .await
                    .ok()?
                    .map_or(UseDisposition::Rejected, |result| result.disposition)
            }
            UseReceipt::Terrain => self
                .root
                .apply_terrain_tool(
                    &permit,
                    self.character,
                    self.holder,
                    fence,
                    reference,
                    encoded,
                    self.terrain_scope()?,
                    None,
                )
                .await
                .ok()?
                .unwrap_or(UseDisposition::Rejected),
            UseReceipt::PromotionScroll(key) => {
                let committed = AdmissionRetryBudget::for_command(self.root)
                    .retry_unavailable(async || {
                        self.root
                            .read_promotion_scroll_receipt(self.character, fence, reference, *key)
                            .await
                            .map_err(|_| super::AdmissionRefusal::Unavailable)
                    })
                    .await
                    .ok()?;
                if committed {
                    UseDisposition::Committed
                } else {
                    UseDisposition::Rejected
                }
            }
            UseReceipt::QuestCorpse(transition) => {
                let committed = self
                    .root
                    .reconcile_character_quest_transition(
                        self.character,
                        fence.character_id,
                        crate::durability::quest_state::QuestTransitionRequest {
                            transition_key: transition.to_string(),
                            cause: crate::durability::quest_state::QuestCause::Command(reference),
                        },
                    )
                    .await
                    .ok()?;
                if committed.is_some() {
                    UseDisposition::Committed
                } else {
                    UseDisposition::Rejected
                }
            }
            UseReceipt::CorpseReward(binding) => {
                let committed = self
                    .root
                    .reconcile_corpse_use_reward(self.character, reference, *binding)
                    .await
                    .ok()?;
                if let Some(receipt) = committed {
                    return ingress.complete_reward_use(reference, receipt.event_id);
                }
                UseDisposition::Rejected
            }
            UseReceipt::SourceBoss(receipt) => {
                let admission = &receipt.admission;
                if !admission.party.iter().any(|member| {
                    member.character_id == fence.character_id
                        && member.game_session_id == reference.game_session_id()
                        && member.runtime_scope == fence.runtime_scope
                        && member.scope_ownership_generation == fence.scope_ownership_generation
                }) {
                    return None;
                }
                let published = self
                    .root
                    .source_boss_lever_admission(
                        self.character,
                        self.holder,
                        admission.clone(),
                        self.reset_epoch,
                        crate::durability::boss_encounter::SourceBossAdmission::ResolveLostUse {
                            published_in_owner: receipt
                                .published
                                .load(std::sync::atomic::Ordering::Acquire),
                        },
                    )
                    .await
                    .ok()?;
                if published {
                    UseDisposition::Committed
                } else {
                    UseDisposition::Rejected
                }
            }
            UseReceipt::Vintage(handover) => {
                if handover.command != reference {
                    return None;
                }
                let committed = self
                    .root
                    .reconcile_vintage_handover(
                        self.character,
                        fence.character_id,
                        (**handover).clone(),
                    )
                    .await
                    .ok()?;
                if committed.is_some() {
                    UseDisposition::Committed
                } else {
                    UseDisposition::NotPossible
                }
            }
            UseReceipt::Coin => {
                match self
                    .root
                    .read_coin_use_receipt(self.character, fence, reference)
                    .await
                    .ok()?
                {
                    Some(true) => UseDisposition::Committed,
                    Some(false) => UseDisposition::NotPossible,
                    None => UseDisposition::Rejected,
                }
            }
        };
        if matches!(receipt, UseReceipt::PromotionScroll(_)) {
            let _runtime = self.runtime.lock().await;
            self.states
                .spell_states
                .lock()
                .await
                .item_uses
                .settle_recovered_promotion_scroll(actor, reference, disposition);
        }
        if matches!(receipt, UseReceipt::CrystalPackage) && disposition == UseDisposition::Committed
        {
            self.states.loop_ground.invalidate();
        }
        ingress.complete_item_use(reference, disposition)?;
        if disposition == UseDisposition::Committed
            && matches!(
                receipt,
                UseReceipt::Terrain | UseReceipt::Craft | UseReceipt::Harvest
            )
        {
            if matches!(receipt, UseReceipt::Terrain) {
                self.states.level_refresh.mark([fence.character_id]);
            }
            if matches!(receipt, UseReceipt::Harvest) {
                self.states.loop_ground.invalidate();
            }
            drop(permit);
            self.refresh_terrain_tools().await;
        }
        Some(())
    }
}
