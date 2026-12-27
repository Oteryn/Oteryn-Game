//! Reconcile a disconnected USE through its original ledger entry before opening a stream.

pub mod house_command;

use crate::durability::command_replay::ReceiptKey;
use crate::durability::quest_state::collect_outcome::RecoverableCollectReceipt;
use crate::foundation::CommandRef;
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{AdmittedSession, UseCommand};
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::{
    ItemMutationReceipt, RotationReply, TerrainQuestController,
};
#[cfg(any(test, feature = "test-support"))]
use oteryn_gameplay_dispatch_core::gameplay_transport::use_receipt_recovery::MOVE_RECOVERY_TERMINAL_BUSY;
use oteryn_protocol_oteryn::world_object::UseDisposition;

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    pub async fn finish_recovered_terrain_use(&self, admitted: &AdmittedSession) {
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
                self.host.refresh_quest_session(session, false).await;
                false
            })
            .await;
        if !applied {
            ingress.set_terrain_quest_controller(controller);
        }
    }

    pub async fn retry_recovered_terrain_use(&self, controller: TerrainQuestController) -> bool {
        let session = controller.fence.game_session_id;
        let ingress = &self.states.command_ingress;
        while let Some(ordinal) = ingress.recovered_terrain_quest(session) {
            let command = UseCommand {
                game_session_id: session,
                command_id: ordinal.get(),
                item_fence: Some(controller.fence),
            };
            if !self.host.after_tool(controller.actor, command).await {
                return false;
            }
            ingress.clear_recovered_terrain_quest(CommandRef::new(session, ordinal));
        }
        true
    }

    pub async fn recover_item_mutation(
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
                        oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(
                            &error,
                        );
                        None
                    }
                };
            }
            ItemMutationReceipt::Move => {
                return self.recover_item_move(lost, reference, fence).await;
            }
            ItemMutationReceipt::RopePull => {
                use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::ReceiptOutcome;
                use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;
                let command = UseCommand {
                    game_session_id: reference.game_session_id(),
                    command_id: reference.command_id().get(),
                    item_fence: Some(fence),
                };
                let disposition = match self.host.committed_loop_move(command).await {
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
                use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::ReceiptOutcome;
                use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;

                let command = UseCommand {
                    game_session_id: reference.game_session_id(),
                    command_id: reference.command_id().get(),
                    item_fence: Some(fence),
                };
                let outcome = match self.host.committed_loop_move(command).await {
                    ReceiptOutcome::Committed(ItemMoveOutcome::Moved) => {
                        if matches!(reply, oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::MapPickupReply::ItemMove)
                            && self.host.finish_replayed_move(lost.runtime_actor?,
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
                self.host.recover_mint_origin(fence, mint).await?;
                return match reply {
                    oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::MapPickupReply::ItemMove => {
                        ingress.complete_item_move(reference, outcome)
                    }
                    oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::MapPickupReply::ItemUse => {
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
                use oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT;
                use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;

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
                        oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(
                            &error,
                        );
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
                    && self
                        .host
                        .finish_replayed_move(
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

    pub async fn recover_item_move(
        &self,
        lost: &AdmittedSession,
        reference: CommandRef,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    ) -> Option<()> {
        self.recover_item_move_outcome(lost, reference, fence, true)
            .await
    }

    pub async fn recover_item_move_outcome(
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
        use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::ReceiptOutcome;
        use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;
        let absent = || {
            settle_absent.then_some(())?;
            self.states
                .command_ingress
                .complete_item_move(reference, ItemMoveOutcome::Rejected)
        };
        let transfer = self.read_committed_item_move(actor, command);
        #[cfg(any(test, feature = "test-support"))]
        let (transfer, checkout_busy) = crate::durability::observe_checkout_refusal(transfer).await;
        #[cfg(not(any(test, feature = "test-support")))]
        let transfer = transfer.await;
        let collect_receipt = match transfer {
            Ok(Some(_)) => Some(RecoverableCollectReceipt::Transfer),
            Err(_error) => {
                #[cfg(any(test, feature = "test-support"))]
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
                match self.host.committed_equipment_move(actor, command).await {
                    ReceiptOutcome::Committed(ItemMoveOutcome::Moved) => None,
                    ReceiptOutcome::Committed(_) => return None,
                    ReceiptOutcome::ReceiptReadFailed(_) | ReceiptOutcome::IssuedUnknown(_) => {
                        return None;
                    }
                    ReceiptOutcome::NotIssued => {
                        match self.host.committed_loop_move(command).await {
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
            && self
                .host
                .finish_replayed_move(actor, command, receipt, false)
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
}

pub fn rotation_command_type(reply: RotationReply) -> u32 {
    match reply {
        RotationReply::WorldUse => oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
        RotationReply::Generic => oteryn_protocol_oteryn::item_rotate::COMMAND_TYPE_ITEM_ROTATE,
        RotationReply::House => oteryn_protocol_oteryn::house_rotation::COMMAND,
    }
}
