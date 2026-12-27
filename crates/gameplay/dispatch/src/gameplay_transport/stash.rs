//! Reachable native locker -> existing Character item fence -> stash conversion.
use super::ComposedFreshAdmission;
pub(super) mod browse;
#[cfg(test)]
pub(super) mod commit_fault;
use super::connection::UseCommand;
use super::equipment_move::native_for_move;
use super::item_ref_admission::NativeItemWeights;
use super::item_view::ItemKey;
use super::session_ingress::UseReceipt;
use super::use_receipt_recovery::HouseCommandReceipt;
use crate::durability::{
    DurabilityError,
    character_stash::{StashReceipt, StashRequest},
    command_replay::CommandReceipt,
};
use crate::foundation::{CommandId, CommandRef, CommandStatus, ExactActorRef};
use oteryn_protocol_oteryn::stash::*;
use oteryn_protocol_oteryn::world_interaction::WorldInteractionWireError;

pub(super) fn rejected_reply(page: u32) -> StashReply {
    StashReply {
        outcome: StashOutcome::Rejected,
        stowed_quantity: 0,
        transaction: None,
        page,
        has_more: false,
        rows: Vec::new(),
    }
}

pub(super) fn receipt_reply(page: u32, receipt: StashReceipt) -> StashReply {
    StashReply {
        outcome: receipt.outcome,
        stowed_quantity: receipt.stowed_quantity,
        transaction: Some(receipt.transaction),
        ..rejected_reply(page)
    }
}

/// Encode the same typed result for world and House connections.
pub(crate) fn encode_command_reply(
    reply: &StashReply,
) -> Result<(CommandStatus, Vec<u8>), WorldInteractionWireError> {
    let payload = encode_stash_reply(reply)?;
    if decode_stash_reply(&payload)? != *reply {
        return Err(WorldInteractionWireError::Malformed);
    }
    let status = if reply.outcome == StashOutcome::Rejected && reply.transaction.is_none() {
        CommandStatus::Rejected
    } else {
        CommandStatus::Accepted
    };
    Ok((status, payload))
}

pub(super) async fn execute(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: StashIntent,
    filter: Option<StashFilter>,
    selected: Option<ItemKey>,
    row_open: bool,
) -> Result<StashReply, DurabilityError> {
    let rejected = rejected_reply(intent.page);
    let Some(fence) = command.item_fence else {
        return Ok(rejected);
    };
    let command_id =
        CommandId::new(command.command_id).map_err(|_| DurabilityError::InvalidStoredState)?;
    let reference = CommandRef::new(command.game_session_id, command_id);
    let wire = super::connection::original_wire(reference, COMMAND_TYPE_STASH_INTENT).map_or_else(
        || {
            encode_stash_query(intent, filter.as_ref())
                .map_err(|_| DurabilityError::InvalidStoredState)
        },
        Ok,
    )?;
    let replay = if intent.action == StashAction::Browse {
        None
    } else {
        match admission
            .probe_owner_receipt(reference, COMMAND_TYPE_STASH_INTENT, &wire, fence)
            .await
        {
            Ok(Some(CommandReceipt::Stash(receipt))) => Some(receipt),
            Ok(Some(_)) => return Ok(rejected),
            // This observation precedes any writer. Keep read failures separate
            // from a stale receipt and from an issued write's uncertain result.
            Err(_) => return Err(DurabilityError::Unavailable),
            Ok(None) => None,
        }
    };
    let mut reply = replay.map_or(rejected, |receipt| receipt_reply(intent.page, receipt));
    let store = super::FreshAdmissionStore::from_root(admission.root.clone());
    let current = super::AdmissionRetryBudget::for_command(admission.root)
        .retry_command_guard(async || store.current_session_at(command.game_session_id).await)
        .await;
    match current {
        Ok((current, _))
            if current.session_state() == super::GameSessionState::Active
                && super::item_fence_of(current) == Some(fence) => {}
        Ok(_) => return Ok(reply),
        Err(_) if replay.is_some() => return Ok(reply),
        Err(_) => return Err(DurabilityError::Unavailable),
    }
    let Some(permit) = admission.optional_spell_lane_permit().await else {
        return if replay.is_some() {
            Ok(reply)
        } else {
            Err(DurabilityError::Unavailable)
        };
    };
    let (native, reachable, hireling) = match access(admission, actor, command).await {
        Ok(access) => access,
        Err(_) if replay.is_some() => return Ok(reply),
        Err(error) => return Err(error),
    };
    let Some(native) = native else {
        return Ok(reply);
    };
    let reachable = reachable || hireling.is_some();
    if replay.is_none() {
        if !reachable {
            reply.outcome = StashOutcome::NoLocker;
            return Ok(reply);
        }
        if intent.action == StashAction::Browse {
            reply.outcome = StashOutcome::Opened;
        } else {
            if intent.action.needs_stash_actions()
                && !admission
                    .states
                    .player_trades
                    .physical_service(command.game_session_id)
            {
                return Ok(reply);
            }
            let request = StashRequest {
                command: reference,
                intent,
                wire: Some((COMMAND_TYPE_STASH_INTENT, wire.clone())),
                source: match selected {
                    Some(ItemKey::Instance(item)) => Some(item),
                    _ => None,
                },
                row_open,
                access_refusal: None,
            };
            if !admission.bind_use_receipt_owner(
                command,
                Some(UseReceipt::HouseCommand(
                    fence,
                    std::sync::Arc::new(HouseCommandReceipt::Stash(intent, wire)),
                )),
            ) {
                return Ok(reply);
            }
            let weights = NativeItemWeights(native).for_admission(admission);
            // A hireling conversion may complete a quest step and advance the root revision.
            let mut slot = admission
                .revision_sequencer
                .acquire(fence.character_id)
                .await;
            let conversion = async {
                if let Some(id) = hireling {
                    admission
                        .root
                        .hireling_stash_conversion(
                            &permit,
                            admission.character,
                            admission.holder,
                            fence,
                            request,
                            native,
                            &weights,
                            admission.channel_id,
                            id,
                        )
                        .await
                } else {
                    admission
                        .root
                        .stash_conversion(
                            &permit,
                            admission.character,
                            admission.holder,
                            fence,
                            request,
                            native,
                            &weights,
                        )
                        .await
                }
            };
            #[cfg(test)]
            let conversion = commit_fault::observe(command.command_id, conversion).await;
            #[cfg(not(test))]
            let conversion = conversion.await;
            slot.observe_committed_action();
            drop(slot);
            // An uncertain conversion may already have changed custody. Forget
            // the weapon cache before either the inline receipt or resume wins.
            if matches!(&conversion, Ok(receipt) if receipt.outcome == StashOutcome::Committed)
                || matches!(
                    &conversion,
                    Err(DurabilityError::CommitOutcomeUnknown | DurabilityError::RootTaskFailed)
                )
            {
                admission
                    .states
                    .attack
                    .lock()
                    .await
                    .forget_weapon(actor, command.game_session_id);
            }
            let committed =
                matches!(&conversion, Ok(receipt) if receipt.outcome == StashOutcome::Committed);
            reply = receipt_reply(intent.page, conversion?);
            if committed {
                drop(permit);
                Box::pin(admission.refresh_quest_session(command.game_session_id, false)).await;
            }
        }
    }
    if reachable {
        let page = if let Some(filter) = filter {
            let catalogue = browse::catalogue(native, admission.states.chat.npc_talk(), &filter);
            admission
                .root
                .read_stash_filtered_page(
                    admission.character,
                    fence.character_id,
                    intent.page,
                    native,
                    &filter,
                    &catalogue,
                )
                .await
        } else {
            admission
                .root
                .read_stash_page(admission.character, fence.character_id, intent.page, native)
                .await
        };
        match page {
            Ok(page) => (reply.rows, reply.has_more) = page,
            // The mutation and its receipt are already durable. The page is a separate read.
            Err(_) if reply.transaction.is_some() => {}
            Err(_) => return Err(DurabilityError::Unavailable),
        }
    }
    Ok(reply)
}

async fn access<'g>(
    admission: &ComposedFreshAdmission<'g, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
) -> Result<
    (
        Option<&'g crate::content::native_gameplay::NativeGameplayState>,
        bool,
        Option<[u8; 16]>,
    ),
    DurabilityError,
> {
    let hireling =
        super::npc_command::hireling_services::stash_access(admission, actor, command).await?;
    let (native, reachable) = {
        let mut runtime = admission.runtime.lock().await;
        let states = admission.states.spell_states.lock().await;
        let live = runtime
            .house_player_control_facts(actor, command.game_session_id)
            .or_else(|_| runtime.player_control_facts(actor, command.game_session_id))
            .is_ok_and(|facts| facts.control_loss.is_none());
        if !live {
            return Ok((None, false, None));
        }
        (
            native_for_move(
                &runtime,
                admission.active_generation,
                states.is_dead(actor),
                states.has_pending_spell_commit(actor, command.game_session_id),
            ),
            super::bundle_map_position(&mut runtime, admission.movement_cells(), actor)
                .as_ref()
                .and_then(super::depot::locker)
                .is_some(),
        )
    };
    Ok((native, reachable, hireling))
}

pub(super) async fn row_action(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: StashRowIntent,
    row_open: bool,
) -> Result<Option<std::num::NonZeroU32>, crate::durability::DurabilityError> {
    let (Some(fence), Ok(command_id)) = (command.item_fence, CommandId::new(command.command_id))
    else {
        return Ok(None);
    };
    let reference = CommandRef::new(command.game_session_id, command_id);
    let permit = admission
        .optional_spell_lane_permit()
        .await
        .ok_or(crate::durability::DurabilityError::Unavailable)?;
    let (native, locker_reachable, hireling) = access(admission, actor, command).await?;
    let Some(native) = native else {
        return Ok(None);
    };
    let request = crate::durability::character_stash::StashRowRequest {
        command: reference,
        intent,
        wire: super::connection::original_wire(reference, COMMAND_TYPE_STASH_ROW_ACTION),
        row_open,
        locker_reachable,
        steward: hireling.map(|id| (admission.channel_id, id)),
    };
    if intent.action.changes_loot_list()
        && let Some(wire) = &request.wire
        && !admission.bind_use_receipt_owner(
            command,
            Some(UseReceipt::HouseCommand(
                fence,
                std::sync::Arc::new(HouseCommandReceipt::StashRow(wire.clone())),
            )),
        )
    {
        return Ok(None);
    }
    let operation = admission.root.stash_row_action(
        &permit,
        admission.character,
        admission.holder,
        fence,
        request,
        native,
    );
    #[cfg(test)]
    let operation = commit_fault::observe(command.command_id, operation);
    operation.await
}
