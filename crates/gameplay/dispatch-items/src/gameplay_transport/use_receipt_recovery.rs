//! Reconcile a disconnected USE through its original ledger entry before opening a stream.

pub mod house_command;

use crate::durability::command_replay::ReceiptKey;
use crate::durability::consume_transform::{ConsumeTransformFences, ConsumeTransformRequest};
use crate::durability::item_craft::{ItemCraftRequest, MapHarvestRequest};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::quest_state::collect_outcome::RecoverableCollectReceipt;
use crate::foundation::CommandRef;
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, UseCommand,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::{
    ItemMutationReceipt, RotationReply, TerrainQuestController, TimedReply, UseReceipt,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item::MagicConverterClock;
#[cfg(any(test, feature = "test-support"))]
use oteryn_gameplay_dispatch_core::gameplay_transport::use_receipt_recovery::MOVE_RECOVERY_TERMINAL_BUSY;
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, decode_use_intent_target, encode_item_use_intent,
};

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

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    /// Settles a retained item receipt that needs no spell lane. `None` keeps the reservation.
    pub async fn recover_item_receipt(
        &self,
        lost: &AdmittedSession,
        reference: CommandRef,
        fence: CurrentCharacterItemFence,
        receipt: UseReceipt,
        wire: Vec<u8>,
    ) -> Option<()> {
        let ingress = &self.states.command_ingress;
        if let UseReceipt::RewardMint = receipt {
            let committed = self
                .root
                .settle_reward_use_receipt(self.character, fence, reference)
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
                .host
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
            if disposition == UseDisposition::Committed {
                self.states.loop_ground.invalidate_casks();
            }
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
                    &self.host.optional_spell_lane_permit().await?,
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
                    &NativeItemWeights(native).for_admission(&self.0),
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
                    .or_insert_with(|| MagicConverterClock {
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
        None
    }

    /// Settles the retained receipt of a use on the World or of a carried item under the lane.
    pub async fn recover_world_use(
        &self,
        lost: &AdmittedSession,
        reference: CommandRef,
        fence: CurrentCharacterItemFence,
        receipt: UseReceipt,
        wire: Vec<u8>,
    ) -> Option<()> {
        let ingress = &self.states.command_ingress;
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

        let permit = self.host.optional_spell_lane_permit().await?;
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
                let weights = NativeItemWeights(native).for_admission(&self.0);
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
                        let _ = self.host.finish_house_clue(actor, &request, &result).await;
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
                            .map_err(|_| AdmissionRefusal::Unavailable)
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
            self.host
                .credit_fishing_try(actor, reference.game_session_id(), attempt)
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
