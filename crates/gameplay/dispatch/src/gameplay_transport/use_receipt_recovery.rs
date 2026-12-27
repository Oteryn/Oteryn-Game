//! Reconcile a disconnected USE through its original ledger entry before opening a stream.
use super::ComposedFreshAdmission;
use super::connection::{AdmittedSession, UseCommand};
use super::session_ingress::{
    ItemMutationReceipt, RotationReply, TerrainQuestController, UseReceipt,
};
use crate::durability::command_replay::ReceiptKey;
use crate::foundation::CommandRef;
use oteryn_protocol_oteryn::world_object::UseDisposition;

#[path = "use_receipt_recovery/house_command.rs"]
mod house_command;
pub(super) use house_command::HouseCommandReceipt;
#[path = "use_receipt_recovery/house_guild_command.rs"]
mod house_guild_command;
pub(super) use house_guild_command::HouseGuildCommandReceipt;

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::use_receipt_recovery::MOVE_RECOVERY_TERMINAL_BUSY;
use oteryn_gameplay_dispatch_items::gameplay_transport::use_receipt_recovery::rotation_command_type;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn settle_pending_world_use_before_release(
        &self,
        admitted: &AdmittedSession,
    ) -> bool {
        let ingress = &self.states.command_ingress;
        let Some(Some((command, _, receipt))) =
            ingress.pending_use_receipt(admitted.game_session_id, admitted.item_fence)
        else {
            return true;
        };
        if !ingress.pending_reconciliation(command) {
            return true;
        }
        match receipt {
            UseReceipt::MountTaming(taming) if taming.has_reserved_subject() => {
                let Some(fence) = admitted.item_fence else {
                    return false;
                };
                self.recover_mount_taming(command, fence, &taming)
                    .await
                    .is_some()
            }
            UseReceipt::QuestDoor(fence, opening) if admitted.item_fence == Some(fence) => self
                .recover_quest_door(command, fence, &opening)
                .await
                .is_some(),
            UseReceipt::QuestDoor(..) => false,
            // An accepted coin exchange needs the original lease to finalize.
            UseReceipt::Coin => self
                .recover_pending_use_receipt_at_loss(admitted, None)
                .await
                .is_some(),
            // Recover the craft receipt and credit its try while the actor can
            // still receive training. Terminal release saves that training next.
            UseReceipt::Fishing(_) => self
                .recover_pending_use_receipt_at_loss(admitted, None)
                .await
                .is_some(),
            _ => true,
        }
    }

    async fn recover_quest_door(
        &self,
        reference: CommandRef,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        opening: &super::quest_door_uses::Receipt,
    ) -> Option<()> {
        let committed = self
            .root
            .reconcile_native_quest_door(
                self.character,
                fence.character_id,
                reference,
                &opening.durable,
            )
            .await
            .ok()?;
        super::quest_door_uses::settle(opening, self, committed.is_some())?;
        let disposition = if committed.is_some() {
            self.schedule_quest_refresh(reference.game_session_id());
            UseDisposition::Committed
        } else {
            UseDisposition::Rejected
        };
        self.states
            .command_ingress
            .complete_item_use(reference, disposition)
    }

    pub(super) async fn finish_recovered_terrain_use(&self, admitted: &AdmittedSession) {
        self.items().finish_recovered_terrain_use(admitted).await;
    }

    pub(super) async fn retry_recovered_terrain_use(
        &self,
        controller: TerrainQuestController,
    ) -> bool {
        self.items().retry_recovered_terrain_use(controller).await
    }

    pub(super) fn bind_use_receipt_owner(
        &self,
        command: UseCommand,
        receipt: Option<UseReceipt>,
    ) -> bool {
        self.owners.bind_use_receipt_owner(command, receipt)
    }

    pub(super) fn mark_use_receipt(&self, command: UseCommand, receipt: Option<UseReceipt>) {
        self.owners.mark_use_receipt(command, receipt)
    }

    pub(super) fn mark_item_mutation(&self, command: CommandRef, receipt: ItemMutationReceipt) {
        self.owners.mark_item_mutation(command, receipt)
    }

    async fn recover_item_mutation(
        &self,
        reference: CommandRef,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        receipt: &ItemMutationReceipt,
        wire: &[u8],
        lost: &AdmittedSession,
    ) -> Option<()> {
        self.items()
            .recover_item_mutation(reference, fence, receipt, wire, lost)
            .await
    }

    /// Recover the original command in its retained loss scope. Live admission
    /// verifies replacement authority first, since a proven Move can finish
    /// its pending quest collection. Recovery does not grant control.
    /// Returning None preserves the original reservation and receipt so a successor
    /// can retry an unreadable receipt without treating the failed read as absence.
    #[cfg(test)]
    pub(super) async fn recover_pending_use_receipt(&self, lost: &AdmittedSession) -> Option<()> {
        self.recover_pending_use_receipt_at_loss(lost, None).await
    }

    pub(super) async fn settle_pending_release_follow_up(
        &self,
        admitted: &AdmittedSession,
    ) -> bool {
        let Some(Some((_, wire, receipt))) = self
            .states
            .command_ingress
            .pending_use_receipt(admitted.game_session_id, admitted.item_fence)
        else {
            return true;
        };
        let needs_settlement = matches!(receipt, UseReceipt::TaskBoard)
            && matches!(
                super::task_board::decode_action(&wire),
                Some((
                    oteryn_gameplay_quests::quest::task_board::full::TaskBoardAction::StartWeekly { .. },
                    _
                ))
            );
        !needs_settlement
            || Box::pin(self.recover_pending_use_receipt_at_loss(admitted, None))
                .await
                .is_some()
    }

    pub(super) async fn recover_pending_use_receipt_at_loss(
        &self,
        lost: &AdmittedSession,
        loss_epoch: Option<crate::foundation::ControlLossEpochRefV1>,
    ) -> Option<()> {
        let ingress = &self.states.command_ingress;
        let Some((reference, wire, receipt)) =
            ingress.pending_use_receipt(lost.game_session_id, lost.item_fence)?
        else {
            return Some(());
        };
        if !ingress.pending_reconciliation(reference) {
            return Some(());
        }
        if let UseReceipt::StoreClaim(original, recovery) = &receipt {
            if lost.item_fence != Some(*original) {
                return None;
            }
            return super::store::recover_claim(self, reference, *original, recovery, &wire).await;
        }
        if let UseReceipt::StorePurchase(original, recovery) = &receipt {
            if lost.item_fence != Some(*original) {
                return None;
            }
            return super::store::recover_purchase(self, reference, recovery).await;
        }
        if let UseReceipt::Prey(fence) = receipt {
            if lost.item_fence != Some(fence) {
                return None;
            }
            let request = oteryn_protocol_oteryn::prey::decode_request(&wire).ok()?;
            let occurrence =
                super::prey::command_occurrence(lost.game_session_id, reference.command_id().get());
            match self
                .root
                .recover_prey_command_receipt(self.character, fence, occurrence, request)
                .await
                .ok()?
            {
                Some(Ok(reply)) => {
                    let payload = oteryn_protocol_oteryn::prey::encode_reply(&reply).ok()?;
                    return ingress.complete_reconciled(reference, false, &payload);
                }
                Some(Err(reason)) => {
                    let mut payload = Vec::new();
                    oteryn_protocol_oteryn::refusal_detail::append_command_refusal_detail(
                        &mut payload,
                        &lost.continuity.selected_capabilities.to_vec(),
                        super::prey::refusal_detail(reason),
                    );
                    return ingress.complete_reconciled(reference, true, &payload);
                }
                None => return ingress.complete_reconciled(reference, true, &[]),
            }
        }
        if let UseReceipt::Charm(fence) = receipt {
            if lost.item_fence != Some(fence) {
                return None;
            }
            return self.recover_charm_progression(lost, reference, &wire).await;
        }
        if let UseReceipt::PartyHunt { fence, binding } = receipt {
            if lost.item_fence != Some(fence) {
                return None;
            }
            let Some(bytes) = self
                .root
                .recover_party_hunt_receipt(self.character, fence, reference, binding)
                .await
                .ok()?
            else {
                return ingress.complete_reconciled(reference, true, &[]);
            };
            return ingress.complete_reconciled(reference, false, &bytes);
        }
        if let UseReceipt::Consumable(retained) = &receipt {
            return self
                .recover_consumable(
                    lost.runtime_actor,
                    UseCommand {
                        game_session_id: lost.game_session_id,
                        command_id: reference.command_id().get(),
                        item_fence: Some(retained.fence),
                    },
                    &wire,
                    &retained.receipt,
                )
                .await;
        }
        let fence = lost.item_fence?;
        if let UseReceipt::Mail(original, receipt) = &receipt {
            if *original != fence {
                return None;
            }
            return super::mail::recover(self, reference, fence, receipt).await;
        }
        if let UseReceipt::MountTaming(retained) = &receipt {
            return self.recover_mount_taming(reference, fence, retained).await;
        }
        if let UseReceipt::QuestDoor(original, opening) = &receipt {
            if *original != fence {
                return None;
            }
            return self.recover_quest_door(reference, fence, opening).await;
        }
        if let UseReceipt::Appearance(original) = receipt {
            if original != fence {
                return None;
            }
            return self
                .recover_appearance_command(reference, fence, &wire)
                .await;
        }
        if let UseReceipt::Vip(original, command_type) = receipt {
            if original != fence {
                return None;
            }
            return super::vip::recover(self, reference, fence, command_type, &wire).await;
        }
        if matches!(
            receipt,
            UseReceipt::RewardMint
                | UseReceipt::ConsumeTransform(_)
                | UseReceipt::FieldRemoval { .. }
                | UseReceipt::Dispenser(_)
                | UseReceipt::Planting(_)
                | UseReceipt::Skinning(_)
                | UseReceipt::Catalyst(_)
                | UseReceipt::Imbuement { .. }
                | UseReceipt::ImbuementItem { .. }
                | UseReceipt::HouseDestroy(_)
                | UseReceipt::TimedItem { .. }
                | UseReceipt::MagicConverter { .. }
                | UseReceipt::MiningPick { .. }
                | UseReceipt::QuickLoot { .. }
        ) {
            return self
                .items()
                .recover_item_receipt(lost, reference, fence, receipt, wire)
                .await;
        }
        if let UseReceipt::HouseTransfer {
            fence: original,
            transition,
            transfer,
        } = receipt
        {
            if original != fence {
                return None;
            }
            let read = self
                .root
                .read_house_transfer_receipt(self.character, reference, transfer)
                .await;
            return match read {
                Ok(Some(payload)) => {
                    ingress.complete_house_transfer(reference, transfer, false, &payload)
                }
                Ok(None) => {
                    let actor = lost.runtime_actor?;
                    let _lane = self.optional_spell_lane_permit().await?;
                    let mut runtime = self.runtime.lock().await;
                    if let Err(error) = super::TransitionFence::Transition(transition).lift(
                        &mut runtime,
                        actor,
                        lost.game_session_id,
                    ) {
                        super::operator_event(&format!(
                            "event=house_transfer_recovery_fence_failed error={error:?}"
                        ));
                        return None;
                    }
                    ingress.complete_house_transfer(
                        reference,
                        transfer,
                        true,
                        &oteryn_protocol_oteryn::house_transfer::HouseTransferRefusal::Unavailable
                            .encode(),
                    )
                }
                Err(error) => {
                    super::report_checkout_failure(&error);
                    None
                }
            };
        }
        if let UseReceipt::HouseGuildCommand(original, receipt) = &receipt {
            if *original != fence {
                return None;
            }
            let payload = Box::pin(
                self.read_house_guild_command_receipt(reference, fence, receipt, loss_epoch),
            )
            .await?;
            return match payload {
                Some(payload) => ingress.complete_reconciled(reference, false, &payload),
                None => ingress.complete_reconciled(reference, true, &[]),
            };
        }
        if let UseReceipt::HouseCommand(original, receipt) = &receipt {
            if *original != fence {
                return None;
            }
            let (rejected, payload) =
                Box::pin(self.read_house_command_receipt(reference, fence, receipt, loss_epoch))
                    .await?;
            return ingress.complete_reconciled(reference, rejected, &payload);
        }
        if let UseReceipt::TaskBoard = receipt {
            use crate::durability::quest_state::QuestCause;
            use crate::durability::task_board::TaskBoardCommand;
            use oteryn_protocol_oteryn::task_board as task_wire;

            let (action, legacy) = super::task_board::decode_action(&wire)?;
            let programme_acceptance = matches!(
                action,
                oteryn_gameplay_quests::quest::task_board::full::TaskBoardAction::StartWeekly { .. }
            );
            let gameplay_fence = self
                .current_quest_fence_durable(reference.game_session_id())
                .await
                .ok()??;
            if gameplay_fence.item_fence() != fence {
                return None;
            }
            let result = self
                .root
                .read_task_board_command_receipt(
                    self.character,
                    gameplay_fence,
                    TaskBoardCommand {
                        cause: QuestCause::Command(reference),
                        action,
                        payload_binding: wire,
                    },
                )
                .await
                .ok()?;
            let Some(result) = result else {
                return ingress.complete_task_board(reference, true, &[]);
            };
            if programme_acceptance
                && result.refusal.is_none()
                && let Some(actor) = lost.runtime_actor
            {
                self.refresh_quest_session(lost.game_session_id, false)
                    .await;
                let quest_entry_committed = super::task_board::quest_entries::after_acceptance(
                    self,
                    actor,
                    UseCommand {
                        game_session_id: lost.game_session_id,
                        command_id: reference.command_id().get(),
                        item_fence: Some(fence),
                    },
                )
                .await;
                if !super::task_board::quest_entries::recovery_can_complete(quest_entry_committed) {
                    // The Board receipt is durable, but its authored quest entry is not yet.
                    // Preserve the ordinal so authenticated recovery retries both as one unit.
                    return None;
                }
            }
            let selected = &lost.continuity.selected_capabilities;
            let payload = if legacy {
                super::task_board::projection::legacy(&result)
                    .and_then(|reply| task_wire::encode_task_board_reply(&reply).ok())?
            } else {
                let catalogue = self.shared_task_board_catalogue()?;
                let reply = super::task_board::projection::full(
                    &result,
                    selected.contains(task_wire::full::CAPABILITY_WEEKLY_RESULTS_V1),
                    selected
                        .contains(task_wire::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1)
                        .then_some(&catalogue.items),
                )?;
                let generation = self.active_generation.and_then(|active| {
                    let digest = active.identity().server_artifact_digest();
                    (Some(digest) == catalogue.content_generation).then_some((
                        digest,
                        super::charm_progression::canonical_races()?,
                        active.native_gameplay()?.creature_profiles(),
                    ))
                });
                let markers =
                    if selected.contains(task_wire::full::CAPABILITY_TASK_BOARD_MARKERS_V1) {
                        super::task_board::projection::markers(
                            &result,
                            generation
                                .as_ref()
                                .map(|(digest, races, _)| (*digest, *races)),
                            |key, revision| {
                                catalogue
                                    .creatures
                                    .binary_search_by(|creature| creature.race.as_str().cmp(key))
                                    .is_ok()
                                    && generation.as_ref().is_some_and(|(_, _, profiles)| {
                                        profiles.records.iter().any(|record| {
                                            let target = &record.profile.target;
                                            target.key == key && target.revision == revision
                                        })
                                    })
                            },
                        )
                    } else {
                        task_wire::full::Markers::default()
                    };
                task_wire::full::encode_reply_with_extensions(
                    &reply,
                    markers,
                    selected
                        .contains(task_wire::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_CLAIMED_V1),
                )
                .ok()?
            };
            return ingress.complete_task_board(reference, false, &payload);
        }
        use crate::durability::command_replay::{CommandReceipt, ReceiptKey};
        if let UseReceipt::HousePodiumSet(original) = receipt {
            use oteryn_protocol_oteryn::house_podium::{COMMAND_SET, SetRefusal, SetResult};
            if original != fence {
                return None;
            }
            let key = ReceiptKey {
                command: reference,
                command_type: COMMAND_SET,
                payload: &wire,
            };
            let (rejected, result) = match self
                .root
                .read_house_podium_set_receipt(self.character, key, fence)
                .await
            {
                Ok(Some(revision)) => (false, SetResult::Accepted { revision }),
                Ok(None) => (true, SetResult::Refused(SetRefusal::StaleSession)),
                Err(error) => {
                    super::report_checkout_failure(&error);
                    return None;
                }
            };
            return ingress.complete_reconciled(reference, rejected, &result.encode());
        }
        let rotation = match &receipt {
            UseReceipt::ItemMutation(mutation) => match mutation.as_ref() {
                ItemMutationReceipt::HouseItemRotation { reply, .. }
                | ItemMutationReceipt::HouseBaseDecoration { reply, .. } => Some(*reply),
                _ => None,
            },
            _ => None,
        };
        if rotation.is_some() || matches!(receipt, UseReceipt::House) {
            let command_type = rotation_command_type(rotation.unwrap_or(RotationReply::WorldUse));
            let result = self
                .root
                .replay_or_fence(
                    ReceiptKey {
                        command: reference,
                        command_type,
                        payload: &wire,
                    },
                    fence,
                )
                .await;
            let disposition = match result.ok()? {
                Some(CommandReceipt::Stale) => Some(UseDisposition::StaleState),
                Some(CommandReceipt::HouseItem(result)) => {
                    if let Some(actor) = lost.runtime_actor {
                        let request =
                            crate::durability::consume_transform::ConsumeTransformRequest {
                                command: reference,
                                intent: wire.clone(),
                                source: [0; 16],
                                target: None,
                            };
                        let _ = self.finish_house_clue(actor, &request, &result).await;
                    }
                    Some(UseDisposition::Committed)
                }
                Some(_) => Some(UseDisposition::Committed),
                None => None,
            };
            if let Some(disposition) = disposition {
                return if let Some(reply) = rotation {
                    ingress.complete_rotation(reference, disposition, reply)
                } else {
                    ingress.complete_item_use(reference, disposition)
                };
            }
        }
        if let UseReceipt::ItemMutation(mutation) = &receipt {
            return self
                .recover_item_mutation(reference, fence, mutation, &wire, lost)
                .await;
        }
        if let UseReceipt::NpcCoinExchange(original) = receipt {
            use crate::durability::coin_exchange::NpcCoinExchangeReceipt;
            use oteryn_protocol_oteryn::npc_service::{
                NpcIntentDisposition, decode_npc_talk_intent,
            };

            if original != fence {
                return None;
            }
            let intent = decode_npc_talk_intent(&wire).ok()?;
            let receipt = self
                .root
                .read_npc_coin_exchange_receipt(
                    self.character,
                    fence,
                    reference,
                    intent.npc_actor.identity,
                    intent.npc_actor.generation,
                )
                .await
                .ok()?;
            let lines = match receipt {
                None => return ingress.complete_npc(reference, NpcIntentDisposition::Rejected),
                Some(NpcCoinExchangeReceipt::Settled(line)) => vec![line],
                Some(NpcCoinExchangeReceipt::Pending) => {
                    // Resume only this durably accepted exchange, without supplying a new request.
                    let outcome = super::npc_command::resume_coin_exchange(
                        self,
                        lost.runtime_actor?,
                        UseCommand {
                            game_session_id: reference.game_session_id(),
                            command_id: reference.command_id().get(),
                            item_fence: Some(fence),
                        },
                    )
                    .await?;
                    if outcome.unknown {
                        return None;
                    }
                    outcome.conversation?.lines
                }
            };
            self.states
                .npc_conversations
                .retain_recovered_bank_lines(reference, lines)?;
            return ingress.complete_npc(reference, NpcIntentDisposition::Ok);
        }
        if matches!(receipt, UseReceipt::BankTalk) {
            let original =
                oteryn_protocol_oteryn::npc_service::decode_npc_talk_intent(&wire).ok()?;
            let outcome = super::npc_command::recover_bank_talk(
                self,
                lost.runtime_actor?,
                UseCommand {
                    game_session_id: reference.game_session_id(),
                    command_id: reference.command_id().get(),
                    item_fence: Some(fence),
                },
                &original,
            )
            .await?;
            if outcome.unknown {
                return None;
            }
            if let Some(conversation) = outcome.conversation {
                self.states
                    .npc_conversations
                    .retain_recovered_bank_lines(reference, conversation.lines)?;
            }
            return ingress.complete_npc(reference, outcome.disposition);
        }
        if let UseReceipt::NpcTrade(intent, mode) = receipt {
            use oteryn_protocol_oteryn::{npc_service, npc_shop};
            let sold =
                super::npc_trade_command::resume_trade(self, fence, reference, &intent, mode)
                    .await
                    .ok()?;
            let absent = sold.is_none();
            let payload = if matches!(mode, super::npc_trade_command::Mode::SellAll { .. }) {
                let step = sold.map_or_else(super::npc_shop::NpcShopStep::rejected, |sold| {
                    super::npc_shop::NpcShopStep::Sold {
                        units: sold.units,
                        gold: sold.gold,
                    }
                });
                npc_shop::encode_npc_shop_result(&step.result()).ok()?
            } else {
                npc_service::encode_npc_intent_result(if absent {
                    npc_service::NpcIntentDisposition::Rejected
                } else {
                    npc_service::NpcIntentDisposition::Ok
                })
            };
            return ingress.complete_reconciled(reference, absent, &payload);
        }
        self.items()
            .recover_world_use(lost, reference, fence, receipt, wire)
            .await
    }
}
