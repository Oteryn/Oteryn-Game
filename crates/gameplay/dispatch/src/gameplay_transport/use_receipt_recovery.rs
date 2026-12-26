//! Reconcile a disconnected USE through its original ledger entry before opening a stream.
use super::connection::{AdmittedSession, UseCommand};
use super::item_ref_admission::NativeItemWeights;
use super::session_ingress::{
    ItemMutationReceipt, RotationReply, TerrainQuestController, TimedReply, UseReceipt,
};
use super::{AdmissionRetryBudget, ComposedFreshAdmission};
use crate::durability::command_replay::ReceiptKey;
use crate::durability::consume_transform::{ConsumeTransformFences, ConsumeTransformRequest};
use crate::durability::item_craft::{ItemCraftRequest, MapHarvestRequest};
use crate::durability::quest_state::collect_outcome::RecoverableCollectReceipt;
use crate::foundation::{CommandId, CommandRef};
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, decode_use_intent_target, encode_item_use_intent,
};

#[path = "use_receipt_recovery/house_command.rs"]
mod house_command;
pub(super) use house_command::HouseCommandReceipt;
#[path = "use_receipt_recovery/house_guild_command.rs"]
mod house_guild_command;
pub(super) use house_guild_command::HouseGuildCommandReceipt;

#[cfg(test)]
tokio::task_local! {
    pub(super) static MOVE_RECOVERY_TERMINAL_BUSY: std::cell::Cell<Option<super::HolderBusy>>;
}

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

    pub(super) fn bind_use_receipt_owner(
        &self,
        command: UseCommand,
        receipt: Option<UseReceipt>,
    ) -> bool {
        if let Ok(id) = CommandId::new(command.command_id) {
            let reference = CommandRef::new(command.game_session_id, id);
            if let Some(receipt) = receipt {
                if let Some(wire) = super::connection::probed_wire(reference) {
                    return self
                        .states
                        .command_ingress
                        .bind_use_receipt(reference, &wire, receipt)
                        .is_some();
                }
                self.states
                    .command_ingress
                    .set_use_receipt(reference, Some(receipt));
                return true;
            }
            self.states.command_ingress.set_use_receipt(reference, None);
            return true;
        }
        false
    }

    pub(super) fn mark_use_receipt(&self, command: UseCommand, receipt: Option<UseReceipt>) {
        self.bind_use_receipt_owner(command, receipt);
    }

    pub(super) fn mark_item_mutation(&self, command: CommandRef, receipt: ItemMutationReceipt) {
        self.states.command_ingress.set_use_receipt(
            command,
            Some(UseReceipt::ItemMutation(std::sync::Arc::new(receipt))),
        );
    }

    async fn recover_item_mutation(
        &self,
        reference: CommandRef,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        receipt: &ItemMutationReceipt,
        wire: &[u8],
        lost: &AdmittedSession,
    ) -> Option<()> {
        let ingress = &self.states.command_ingress;
        let (disposition, reply) = match receipt {
            ItemMutationReceipt::HouseWrap {
                house,
                fence: original,
                request,
            } => {
                if *original != fence {
                    return None;
                }
                return match self
                    .root
                    .recover_house_wrap_receipt(
                        self.holder,
                        fence,
                        house,
                        reference.command_id().get(),
                        *request,
                    )
                    .await
                {
                    Ok(Some(reply @ oteryn_protocol_oteryn::house_wrap::Reply::Committed(_))) => {
                        ingress.complete_house_wrap(reference, reply)
                    }
                    Ok(None) => ingress.complete_house_wrap(
                        reference,
                        oteryn_protocol_oteryn::house_wrap::Reply::Refused(
                            oteryn_protocol_oteryn::house_wrap::Refusal::Stale,
                        ),
                    ),
                    // A fenced refusal can conceal an existing receipt.
                    Ok(Some(oteryn_protocol_oteryn::house_wrap::Reply::Refused(_))) => None,
                    Err(error) => {
                        super::report_checkout_failure(&error);
                        None
                    }
                };
            }
            ItemMutationReceipt::Move => {
                return self.recover_item_move(lost, reference, fence).await;
            }
            ItemMutationReceipt::RopePull => {
                use super::ReceiptOutcome;
                use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;
                let command = UseCommand {
                    game_session_id: reference.game_session_id(),
                    command_id: reference.command_id().get(),
                    item_fence: Some(fence),
                };
                let disposition = match super::loop_move::committed_loop_move(self, command).await {
                    ReceiptOutcome::Committed(ItemMoveOutcome::Moved) => UseDisposition::Committed,
                    ReceiptOutcome::NotIssued => UseDisposition::Rejected,
                    ReceiptOutcome::Committed(_)
                    | ReceiptOutcome::ReceiptReadFailed(_)
                    | ReceiptOutcome::IssuedUnknown(_) => return None,
                };
                return ingress.complete_item_use(reference, disposition);
            }
            ItemMutationReceipt::UnissuedMove => {
                return ingress.complete_item_move(
                    reference,
                    oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Rejected,
                );
            }
            ItemMutationReceipt::MapPickup { mint, reply } => {
                use super::ReceiptOutcome;
                use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;

                let command = UseCommand {
                    game_session_id: reference.game_session_id(),
                    command_id: reference.command_id().get(),
                    item_fence: Some(fence),
                };
                let outcome = match super::loop_move::committed_loop_move(self, command).await {
                    ReceiptOutcome::Committed(ItemMoveOutcome::Moved) => {
                        if matches!(reply, super::session_ingress::MapPickupReply::ItemMove)
                            && super::quest_collections::finish_replayed_move(
                                self,
                                lost.runtime_actor?,
                                command,
                                RecoverableCollectReceipt::LoopMove,
                                false,
                            )
                            .await
                            .is_err()
                        {
                            return None;
                        }
                        ItemMoveOutcome::Moved
                    }
                    ReceiptOutcome::Committed(outcome) => outcome,
                    // Only a successful custody read can prove the original move absent.
                    ReceiptOutcome::NotIssued => ItemMoveOutcome::Rejected,
                    ReceiptOutcome::ReceiptReadFailed(_) | ReceiptOutcome::IssuedUnknown(_) => {
                        return None;
                    }
                };
                super::loop_move::map_pickup::recover_mint_origin(self, fence, mint).await?;
                return match reply {
                    super::session_ingress::MapPickupReply::ItemMove => {
                        ingress.complete_item_move(reference, outcome)
                    }
                    super::session_ingress::MapPickupReply::ItemUse => {
                        let disposition = match outcome {
                            ItemMoveOutcome::Moved => UseDisposition::Committed,
                            ItemMoveOutcome::Rejected => UseDisposition::Rejected,
                            _ => return None,
                        };
                        ingress.complete_item_use(reference, disposition)
                    }
                };
            }
            ItemMutationReceipt::HouseMove(original) => {
                use crate::durability::item_loop_move::LoopMoveReplay;
                use oteryn_protocol_oteryn::item_view::{
                    COMMAND_TYPE_ITEM_MOVE_INTENT, ItemMoveOutcome,
                };

                if original.fence() != fence {
                    return None;
                }
                // Another command-9 owner may have committed before the House probe.
                // The generic reader treats named-House rows as conflicting.
                if self
                    .recover_item_move_outcome(lost, reference, fence, false)
                    .await
                    .is_some()
                {
                    return Some(());
                }
                let replay = match self
                    .root
                    .read_house_item_loop_move_receipt(
                        self.character,
                        self.holder,
                        original,
                        ReceiptKey {
                            command: reference,
                            command_type: COMMAND_TYPE_ITEM_MOVE_INTENT,
                            payload: wire,
                        },
                    )
                    .await
                {
                    Ok(replay) => replay,
                    Err(error) => {
                        // The move may already have committed. Retain the exact pending command.
                        super::report_checkout_failure(&error);
                        return None;
                    }
                };
                match replay {
                    LoopMoveReplay::Moved => {
                        return ingress.complete_item_move(reference, ItemMoveOutcome::Moved);
                    }
                    // An equipment move can have committed before the House probe
                    // was retried. A House miss cannot settle its ordinal by itself.
                    LoopMoveReplay::Absent => {
                        return self.recover_item_move(lost, reference, fence).await;
                    }
                    // A conflicting row may be a legacy receipt lacking the wire binding.
                    // Preserve the reservation unless a different owner proves success.
                    LoopMoveReplay::Conflicting => return None,
                }
            }
            ItemMutationReceipt::MailboxPost { item, mailbox } => {
                use crate::durability::mail::MailPostReplay;
                use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;

                let replay = self
                    .root
                    .read_admitted_mail_post_receipt(
                        self.character,
                        self.holder,
                        fence,
                        reference,
                        *item,
                        *mailbox,
                    )
                    .await
                    .ok()??;
                let outcome = match replay {
                    MailPostReplay::Posted => ItemMoveOutcome::Moved,
                    MailPostReplay::Absent | MailPostReplay::Conflicting => {
                        ItemMoveOutcome::Rejected
                    }
                };
                return ingress.complete_item_move(reference, outcome);
            }
            ItemMutationReceipt::ChannelRotation { intent, reply, .. } => (
                self.root
                    .read_channel_rotation_receipt(
                        self.character,
                        fence,
                        reference,
                        rotation_command_type(*reply),
                        intent.clone(),
                    )
                    .await
                    .ok()?
                    .unwrap_or(UseDisposition::Rejected),
                *reply,
            ),
            ItemMutationReceipt::HouseItemRotation {
                house,
                request,
                reply,
            } => (
                self.root
                    .reconcile_house_item_action(self.holder, fence, house, request)
                    .await
                    .ok()?
                    .map_or(UseDisposition::NotPossible, |result| result.disposition),
                *reply,
            ),
            ItemMutationReceipt::HouseBaseDecoration {
                house,
                bundle,
                intent,
                reply,
            } => (
                self.root
                    .reconcile_house_base_decoration(
                        self.holder,
                        fence,
                        house,
                        *bundle,
                        reference,
                        intent,
                    )
                    .await
                    .ok()?
                    .unwrap_or(UseDisposition::NotPossible),
                *reply,
            ),
            ItemMutationReceipt::InboxWithdrawal(item) => {
                use crate::durability::item_loop_move::DepotSearchRetrieval;
                use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;
                let recovered = self
                    .root
                    .read_mail_withdrawal_receipt(self.character, fence, reference, *item)
                    .await
                    .ok()?;
                let outcome = match recovered {
                    Some(DepotSearchRetrieval::Retrieved(0)) => ItemMoveOutcome::NoRoom,
                    Some(DepotSearchRetrieval::Retrieved(_)) => ItemMoveOutcome::Moved,
                    Some(DepotSearchRetrieval::NotFound) => ItemMoveOutcome::Stale,
                    None => ItemMoveOutcome::Rejected,
                };
                if outcome == ItemMoveOutcome::Moved
                    && super::quest_collections::finish_replayed_move(
                        self,
                        lost.runtime_actor?,
                        UseCommand {
                            game_session_id: reference.game_session_id(),
                            command_id: reference.command_id().get(),
                            item_fence: Some(fence),
                        },
                        RecoverableCollectReceipt::InboxWithdrawal(*item),
                        false,
                    )
                    .await
                    .is_err()
                {
                    return None;
                }
                return ingress.complete_item_move(reference, outcome);
            }
        };
        ingress.complete_rotation(reference, disposition, reply)?;
        if disposition == UseDisposition::Committed
            && matches!(
                receipt,
                ItemMutationReceipt::ChannelRotation { map: true, .. }
            )
        {
            self.refresh_terrain_tools().await;
        }
        Some(())
    }

    async fn recover_item_move(
        &self,
        lost: &AdmittedSession,
        reference: CommandRef,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    ) -> Option<()> {
        self.recover_item_move_outcome(lost, reference, fence, true)
            .await
    }

    async fn recover_item_move_outcome(
        &self,
        lost: &AdmittedSession,
        reference: CommandRef,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        settle_absent: bool,
    ) -> Option<()> {
        let actor = lost.runtime_actor?;
        let command = UseCommand {
            game_session_id: reference.game_session_id(),
            command_id: reference.command_id().get(),
            item_fence: Some(fence),
        };
        use super::ReceiptOutcome;
        use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;
        let absent = || {
            settle_absent.then_some(())?;
            self.states
                .command_ingress
                .complete_item_move(reference, ItemMoveOutcome::Rejected)
        };
        let transfer = self.read_committed_item_move(actor, command);
        #[cfg(test)]
        let (transfer, checkout_busy) = crate::durability::observe_checkout_refusal(transfer).await;
        #[cfg(not(test))]
        let transfer = transfer.await;
        let collect_receipt = match transfer {
            Ok(Some(_)) => Some(RecoverableCollectReceipt::Transfer),
            Err(_error) => {
                #[cfg(test)]
                if let (
                    crate::durability::item_transfer::ItemTransferError::Unavailable(
                        crate::durability::DurabilityError::RootNotReady,
                    ),
                    Some(busy),
                ) = (_error, checkout_busy)
                {
                    let _ =
                        MOVE_RECOVERY_TERMINAL_BUSY.try_with(|terminal| terminal.set(Some(busy)));
                }
                return None;
            }
            Ok(None) => {
                // Match live Command 9: transfer, equipment, then the inventory loop.
                match super::equipment_move::committed_equipment_move(self, actor, command).await {
                    ReceiptOutcome::Committed(ItemMoveOutcome::Moved) => None,
                    ReceiptOutcome::Committed(_) => return None,
                    ReceiptOutcome::ReceiptReadFailed(_) | ReceiptOutcome::IssuedUnknown(_) => {
                        return None;
                    }
                    ReceiptOutcome::NotIssued => {
                        match super::loop_move::committed_loop_move(self, command).await {
                            ReceiptOutcome::Committed(ItemMoveOutcome::Moved) => {
                                Some(RecoverableCollectReceipt::LoopMove)
                            }
                            ReceiptOutcome::NotIssued => return absent(),
                            ReceiptOutcome::Committed(_) => return None,
                            ReceiptOutcome::ReceiptReadFailed(_)
                            | ReceiptOutcome::IssuedUnknown(_) => return None,
                        }
                    }
                }
            }
        };
        if let Some(receipt) = collect_receipt
            && super::quest_collections::finish_replayed_move(self, actor, command, receipt, false)
                .await
                .is_err()
        {
            return None;
        }
        self.states.command_ingress.complete_item_move(
            reference,
            oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved,
        )
    }

    pub(super) fn record_crystal_outcome(&self, command: UseCommand, disposition: UseDisposition) {
        self.mark_use_receipt(command, Some(UseReceipt::CrystalOutcome(disposition)));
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
        if let UseReceipt::RewardMint = receipt {
            let committed = self
                .root
                .read_reward_use_receipt(self.character, fence, reference)
                .await
                .ok()?;
            return ingress.complete_item_use(
                reference,
                if committed {
                    UseDisposition::Committed
                } else {
                    UseDisposition::Rejected
                },
            );
        }
        if let UseReceipt::ConsumeTransform(intent) = receipt {
            let disposition = self
                .root
                .read_consume_transform_receipt(self.character, fence, reference, intent)
                .await
                .ok()?
                .map_or(UseDisposition::Rejected, |result| result.disposition);
            return ingress.complete_item_use(reference, disposition);
        }
        if let UseReceipt::FieldRemoval { tool, binding } = receipt {
            let committed = self
                .read_field_removal_receipt(fence, reference.command_id().get(), tool, binding)
                .await?;
            return ingress.complete_item_use(
                reference,
                if committed {
                    UseDisposition::Committed
                } else {
                    UseDisposition::Rejected
                },
            );
        }
        if let UseReceipt::Dispenser(intent) = receipt {
            let result = self
                .root
                .read_consume_transform_receipt(self.character, fence, reference, intent)
                .await
                .ok()?;
            let disposition = match result {
                Some(result) if result.recipe.as_deref() == Some("oteryn:dispenser.fill") => {
                    result.disposition
                }
                Some(_) | None => UseDisposition::Rejected,
            };
            return ingress.complete_item_use(reference, disposition);
        }
        if let UseReceipt::Planting(intent) = receipt {
            let result = self
                .root
                .read_consume_transform_receipt(self.character, fence, reference, intent)
                .await
                .ok()?;
            let disposition = match result {
                Some(result)
                    if result.recipe.as_deref().is_some_and(|recipe| {
                        recipe.starts_with("oteryn:planting.")
                            || recipe == oteryn_gameplay_items::novelty_items::WATERING_RECIPE
                    }) =>
                {
                    result.disposition
                }
                Some(_) | None => UseDisposition::Rejected,
            };
            if disposition == UseDisposition::Committed {
                self.states.loop_ground.invalidate();
            }
            return ingress.complete_item_use(reference, disposition);
        }
        if let UseReceipt::Skinning(intent) = receipt {
            let native = self.active_generation?.native_gameplay()?;
            let result = self
                .root
                .skin_corpse(
                    &self.optional_spell_lane_permit().await?,
                    self.character,
                    self.holder,
                    fence,
                    crate::durability::item_craft::SkinningRequest {
                        craft: ItemCraftRequest {
                            command: reference,
                            source: [0; 16],
                            tool: None,
                            ingredient: None,
                            station: None,
                            gathering: None,
                            enchanting: None,
                            intent,
                        },
                        corpse: [0; 16],
                        actor_position: [0; 3],
                        actor_map_revision_digest: [0; 32],
                    },
                    native,
                    &NativeItemWeights(native).for_admission(self),
                    self.imported_charms,
                    true,
                )
                .await
                .ok()?;
            let disposition = result.map_or(UseDisposition::Rejected, |result| result.disposition);
            if disposition == UseDisposition::Committed {
                self.states.loop_ground.invalidate();
            }
            return ingress.complete_item_use(reference, disposition);
        }
        if let UseReceipt::Catalyst(occurrence) = receipt {
            use crate::durability::character_proficiency::ProficiencyCause;

            let binding = self.progression_binding(lost.game_session_id)?;
            let catalogue = self.proficiency_catalogue.as_ref()?;
            let definitions = catalogue.for_content(&binding.context.content)
                as std::sync::Arc<
                    dyn crate::durability::character_proficiency::ProficiencyDefinitions,
                >;
            let (tracks, result) = self
                .root
                .read_character_proficiency_with_definitions(
                    self.character,
                    fence.character_id,
                    Some(occurrence),
                    definitions,
                )
                .await
                .ok()?;
            let Some(receipt) =
                result.filter(|receipt| receipt.cause == ProficiencyCause::Catalyst)
            else {
                return ingress.complete_item_use(reference, UseDisposition::Rejected);
            };
            let mut sessions = self.states.proficiencies.lock().ok()?;
            let session = sessions.entry(lost.game_session_id).or_default();
            for stored in &tracks {
                let item = stored.state.item_key();
                if receipt
                    .lines
                    .iter()
                    .any(|line| line.after().item_key() == item)
                    && let Some(track) = catalogue.live_track(stored)
                {
                    session.install_track(item, track);
                }
            }
            drop(sessions);
            return ingress.complete_item_use(reference, UseDisposition::Committed);
        }
        if let UseReceipt::Imbuement { binding } = receipt {
            let result = self
                .root
                .read_imbuement_command(
                    self.character,
                    lost.game_session_id,
                    reference.command_id().get(),
                    binding,
                )
                .await
                .ok()?;
            return ingress.complete_imbuement(reference, result);
        }
        if let UseReceipt::ImbuementItem { binding } = receipt {
            let result = self
                .root
                .read_imbuement_item_command(
                    self.character,
                    lost.game_session_id,
                    reference.command_id().get(),
                    binding,
                )
                .await
                .ok()?;
            let disposition = match result {
                Some(oteryn_protocol_oteryn::imbuement::ImbuementResult::Ok) => {
                    UseDisposition::Committed
                }
                Some(_) => UseDisposition::StaleState,
                None => UseDisposition::Rejected,
            };
            return ingress.complete_item_use(reference, disposition);
        }
        if let UseReceipt::HouseDestroy(input) = receipt {
            let result = self
                .root
                .read_house_furniture_destroy_receipt(self.character, fence, (*input).clone())
                .await
                .ok()?;
            let disposition = match result {
                Some(
                    crate::durability::house_furniture_destroy::HouseDestroyOutcome::Committed
                    | crate::durability::house_furniture_destroy::HouseDestroyOutcome::FailedRoll,
                ) => UseDisposition::Committed,
                Some(crate::durability::house_furniture_destroy::HouseDestroyOutcome::NoAccess) => {
                    UseDisposition::Rejected
                }
                Some(crate::durability::house_furniture_destroy::HouseDestroyOutcome::Stale) => {
                    UseDisposition::StaleState
                }
                None => UseDisposition::Rejected,
            };
            return ingress.complete_item_use(reference, disposition);
        }
        if let UseReceipt::TimedItem {
            transaction,
            binding,
            reply,
        } = receipt
        {
            // A checkpoint retries `lane.pending` while holding this lock. Keep the
            // receipt read in the same critical section so recovery cannot observe
            // "not committed", wait for the clock, and then retain Rejected after
            // either the equipped or custody retry commits this request.
            let mut clocks = if matches!(reply, TimedReply::Standalone) {
                Some(self.states.timed_items.sessions.lock().await)
            } else {
                None
            };
            let result = self
                .root
                .read_timed_command(self.character, lost.game_session_id, transaction, binding)
                .await
                .ok()?;
            if let Some(clocks) = clocks.as_mut()
                && let Some(clock) = clocks.get_mut(&lost.game_session_id)
            {
                clock.settle_pending_use(
                    transaction,
                    binding,
                    result.as_ref().is_some_and(|result| {
                        result.disposition
                            == oteryn_protocol_oteryn::timed_item::TimedDisposition::Ok
                    }),
                );
            }
            return match reply {
                TimedReply::NativeUse => ingress.complete_item_use(
                    reference,
                    if result.is_some_and(|result| {
                        result.disposition
                            == oteryn_protocol_oteryn::timed_item::TimedDisposition::Ok
                    }) {
                        UseDisposition::Committed
                    } else {
                        UseDisposition::Rejected
                    },
                ),
                TimedReply::Standalone => ingress.complete_timed_item(
                    reference,
                    result.unwrap_or_else(|| {
                        oteryn_protocol_oteryn::timed_item::TimedItemResult::refused(
                            oteryn_protocol_oteryn::timed_item::TimedDisposition::Rejected,
                        )
                    }),
                ),
            };
        }
        if let UseReceipt::MagicConverter {
            transaction,
            converter,
        } = receipt
        {
            let on = match self
                .root
                .read_magic_converter_toggle(
                    self.character,
                    self.holder,
                    fence,
                    transaction,
                    converter,
                )
                .await
            {
                Ok(Some(on)) => on,
                Ok(None) => {
                    return ingress.complete_item_use(reference, UseDisposition::Rejected);
                }
                Err(_) => return None,
            };
            let mut active = self.states.timed_items.magic_converters.lock().await;
            if on {
                active
                    .entry(reference.game_session_id())
                    .or_insert_with(|| super::timed_item::MagicConverterClock {
                        nonce: transaction,
                        serial: 0,
                        refused: None,
                        pending: None,
                    });
            } else {
                active.remove(&reference.game_session_id());
            }
            return ingress.complete_item_use(reference, UseDisposition::Committed);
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
        if let UseReceipt::MiningPick { binding } = receipt {
            let disposition = self
                .root
                .read_pick_refining_receipt(self.character, fence, reference, binding)
                .await
                .ok()?
                .map_or(UseDisposition::Rejected, |_| UseDisposition::Committed);
            return ingress.complete_item_use(reference, disposition);
        }
        if let UseReceipt::QuickLoot { command_type } = receipt {
            let result = self
                .root
                .read_quick_loot_command_receipt(
                    self.character,
                    fence,
                    reference,
                    wire,
                    command_type,
                )
                .await
                .ok()?;
            return match result {
                Some(Ok(payload)) => ingress.complete_quick_loot(reference, false, &payload),
                Some(Err(_)) | None => ingress.complete_quick_loot(reference, true, &[]),
            };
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
        let actor = lost.runtime_actor?;
        let intent =
            decode_use_intent_target(&lost.continuity.selected_capabilities.to_vec(), &wire)
                .ok()?;
        let encoded = encode_item_use_intent(&intent).ok()?;
        // A terminal result can complete the ledger without lane-owned gameplay cleanup.
        let probe = async || {
            Some(match receipt {
                UseReceipt::CrystalOutcome(disposition) => Some(disposition),
                _ => None,
            })
        };
        if let Some(disposition) = probe().await? {
            return ingress.complete_item_use(reference, disposition);
        }

        let permit = self.optional_spell_lane_permit().await?;
        if !ingress.pending_reconciliation(reference) {
            return Some(());
        }
        let disposition = match receipt {
            UseReceipt::Appearance(_)
            | UseReceipt::StorePurchase(..)
            | UseReceipt::StoreClaim(..)
            | UseReceipt::ItemMutation(_)
            | UseReceipt::RewardMint
            | UseReceipt::ConsumeTransform(_)
            | UseReceipt::FieldRemoval { .. }
            | UseReceipt::Dispenser(_)
            | UseReceipt::Planting(_)
            | UseReceipt::Skinning(_)
            | UseReceipt::Catalyst(_)
            | UseReceipt::Charm(_)
            | UseReceipt::Imbuement { .. }
            | UseReceipt::ImbuementItem { .. }
            | UseReceipt::MiningPick { .. }
            | UseReceipt::HouseTransfer { .. }
            | UseReceipt::HouseDestroy(_)
            | UseReceipt::HousePodiumSet(_)
            | UseReceipt::BankTalk
            | UseReceipt::NpcCoinExchange(_)
            | UseReceipt::NpcTrade(_, _)
            | UseReceipt::MountTaming(_)
            | UseReceipt::Mail(..)
            | UseReceipt::QuestDoor(..)
            | UseReceipt::Consumable(_)
            | UseReceipt::Forge(_)
            | UseReceipt::PackedNpcTrade
            | UseReceipt::PartyHunt { .. }
            | UseReceipt::Prey(_)
            | UseReceipt::HouseCommand(..)
            | UseReceipt::HouseGuildCommand(..)
            | UseReceipt::TimedItem { .. }
            | UseReceipt::Vip(..) => return None,
            UseReceipt::MagicConverter { .. } => return None,
            UseReceipt::QuickLoot { .. } | UseReceipt::TaskBoard => return None,
            UseReceipt::Drome => {
                self.recover_drome_use(actor, fence, reference, &wire, &encoded)
                    .await?
            }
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
            UseReceipt::Craft | UseReceipt::Fishing(_) | UseReceipt::RewardBag(_) => {
                let (source, intent) = if let UseReceipt::RewardBag(instance) = receipt {
                    use crate::durability::item_craft::REWARD_BAG_INSTANCE_INTENT_TAG;

                    (
                        instance,
                        [REWARD_BAG_INSTANCE_INTENT_TAG, instance.as_slice()].concat(),
                    )
                } else {
                    ([0; 16], encoded)
                };
                let native = self.active_generation?.native_gameplay()?;
                let weights = NativeItemWeights(native).for_admission(self);
                if matches!(receipt, UseReceipt::Craft)
                    && let Some(result) = self
                        .root
                        .craft_soul_core(
                            &permit,
                            self.character,
                            self.holder,
                            fence,
                            crate::durability::item_craft::soulpit::SoulCoreCraftRequest {
                                command: reference,
                                source: [0; 16],
                                target: [0; 16],
                                intent: intent.clone(),
                                ground: None,
                            },
                            native,
                            &weights,
                            true,
                        )
                        .await
                        .ok()?
                {
                    result
                } else {
                    self.root
                        .craft_item(
                            &permit,
                            self.character,
                            self.holder,
                            fence,
                            ItemCraftRequest {
                                command: reference,
                                source,
                                tool: None,
                                ingredient: None,
                                station: None,
                                gathering: None,
                                enchanting: None,
                                intent,
                            },
                            native,
                            &weights,
                            true,
                        )
                        .await
                        .ok()?
                        .unwrap_or(UseDisposition::Rejected)
                }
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
                match self
                    .root
                    .reconcile_house_item_action(self.holder, fence, &house, &request)
                    .await
                    .ok()?
                {
                    Some(result) => {
                        let _ = self.finish_house_clue(actor, &request, &result).await;
                        result.disposition
                    }
                    None => {
                        self.states
                            .spell_states
                            .lock()
                            .await
                            .pending_house_clues
                            .retain(|memo| memo.command != reference);
                        UseDisposition::Rejected
                    }
                }
            }
            UseReceipt::Harvest => {
                let native = self.active_generation?.native_gameplay()?;
                let disposition = self
                    .root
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
                    .map_or(UseDisposition::Rejected, |result| result.disposition);
                self.settle_harvest_opening(actor, reference, disposition)
                    .await;
                disposition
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
            UseReceipt::Coin => self.recover_coin_use(&permit, fence, reference).await?,
            UseReceipt::CrystalOutcome(_) => {
                // A write can commit after the first probe while we wait for the lane.
                probe().await?.unwrap_or(UseDisposition::Rejected)
            }
            UseReceipt::PromotionScroll(key) => {
                let committed = AdmissionRetryBudget::for_command(self.root)
                    .retry_unavailable(async || {
                        self.root
                            .read_promotion_scroll_receipt(self.character, fence, reference, key)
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
        if matches!(receipt, UseReceipt::Craft | UseReceipt::Fishing(_))
            && disposition == UseDisposition::Committed
        {
            self.states.loop_ground.invalidate();
        }
        if let UseReceipt::Fishing(attempt) = &receipt
            && disposition == UseDisposition::Committed
        {
            drop(permit);
            self.credit_fishing_try(actor, reference.game_session_id(), attempt)
                .await;
            ingress.complete_item_use(reference, disposition)?;
            self.refresh_terrain_tools().await;
            return Some(());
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

fn rotation_command_type(reply: RotationReply) -> u32 {
    match reply {
        RotationReply::WorldUse => oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
        RotationReply::Generic => oteryn_protocol_oteryn::item_rotate::COMMAND_TYPE_ITEM_ROTATE,
        RotationReply::House => oteryn_protocol_oteryn::house_rotation::COMMAND,
    }
}
