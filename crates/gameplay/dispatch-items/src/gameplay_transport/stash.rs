//! Reachable native locker -> existing Character item fence -> stash conversion.

pub mod browse;

use crate::durability::DurabilityError;
use crate::durability::character_stash::{StashReceipt, StashRequest};
use crate::durability::command_replay::CommandReceipt;
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt;
#[cfg(any(test, feature = "test-support"))]
use oteryn_gameplay_dispatch_core::gameplay_transport::stash::commit_fault;
use oteryn_gameplay_dispatch_core::gameplay_transport::stash::rejected_reply;
use oteryn_gameplay_dispatch_core::gameplay_transport::use_receipt_recovery::house_command::HouseCommandReceipt;
use oteryn_protocol_oteryn::stash::{
    COMMAND_TYPE_STASH_INTENT, COMMAND_TYPE_STASH_ROW_ACTION, StashAction, StashFilter,
    StashIntent, StashOutcome, StashReply, StashRowIntent, encode_stash_query,
};

pub fn receipt_reply(page: u32, receipt: StashReceipt) -> StashReply {
    StashReply {
        outcome: receipt.outcome,
        stowed_quantity: receipt.stowed_quantity,
        transaction: Some(receipt.transaction),
        ..rejected_reply(page)
    }
}

pub async fn execute(
    admission: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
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
    let wire = oteryn_gameplay_dispatch_core::gameplay_transport::connection::routing::receipt::original_wire(reference, COMMAND_TYPE_STASH_INTENT).map_or_else(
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
            .host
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
    let store =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(admission.root.clone());
    let current =
        oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
            admission.root,
        )
        .retry_command_guard(async || store.current_session_at(command.game_session_id).await)
        .await;
    match current {
        Ok((current, _))
            if current.session_state() == crate::foundation::GameSessionState::Active
                && oteryn_gameplay_dispatch_core::gameplay_transport::item_fence_of(current)
                    == Some(fence) => {}
        Ok(_) => return Ok(reply),
        Err(_) if replay.is_some() => return Ok(reply),
        Err(_) => return Err(DurabilityError::Unavailable),
    }
    let Some(permit) = admission.host.optional_spell_lane_permit().await else {
        return if replay.is_some() {
            Ok(reply)
        } else {
            Err(DurabilityError::Unavailable)
        };
    };
    let (native, reachable, hireling) = match admission.host.access(actor, command).await {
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
            let weights = NativeItemWeights(native).for_admission(&admission.0);
            // A hireling conversion may complete a quest step and advance the root revision.
            let mut slot = admission
                .revision_sequencer
                .acquire(fence.character_id)
                .await;
            let ground = if hireling.is_none()
                && matches!(intent.action, StashAction::Stow(_))
                && request.source.is_some()
                && admission
                    .states
                    .player_trades
                    .physical_service(command.game_session_id)
            {
                use oteryn_gameplay_dispatch_core::gameplay_transport::{
                    bundle_map_position::bundle_map_position,
                    loop_move::{ground_cell, sha256_revision},
                };
                let mut runtime = admission.runtime.lock().await;
                let pin = runtime.content_pin();
                let content_revision = sha256_revision(pin.server_artifact_digest());
                let placement_context = pin.frame_binding_digest().to_vec();
                bundle_map_position(&mut runtime, admission.movement_cells(), actor).map(|pos| {
                    crate::durability::item_loop_move::LoopGround {
                        spatial_position: ground_cell(pos.at.x, pos.at.y, pos.at.floor),
                        map_revision: crate::map::overlay::map_revision(pos.map.overlay.base()),
                        content_revision,
                        placement_context,
                    }
                })
            } else {
                None
            };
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
                } else if let Some(at) = ground {
                    admission
                        .root
                        .stash_conversion_with_ground(
                            &permit,
                            admission.character,
                            admission.holder,
                            fence,
                            request,
                            native,
                            &weights,
                            at,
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
            #[cfg(any(test, feature = "test-support"))]
            let conversion = commit_fault::observe(command.command_id, conversion).await;
            #[cfg(not(any(test, feature = "test-support")))]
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
                Box::pin(
                    admission
                        .host
                        .refresh_quest_session(command.game_session_id, false),
                )
                .await;
            }
        }
    }
    if reachable {
        let page = if let Some(filter) = filter {
            let catalogue = crate::gameplay_transport::stash::browse::catalogue(
                native,
                admission.states.chat.npc_talk(),
                &filter,
            );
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

pub async fn row_action(
    admission: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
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
        .host
        .optional_spell_lane_permit()
        .await
        .ok_or(crate::durability::DurabilityError::Unavailable)?;
    let (native, locker_reachable, hireling) = admission.host.access(actor, command).await?;
    let Some(native) = native else {
        return Ok(None);
    };
    let request = crate::durability::character_stash::StashRowRequest {
        command: reference,
        intent,
        wire: oteryn_gameplay_dispatch_core::gameplay_transport::connection::routing::receipt::original_wire(reference, COMMAND_TYPE_STASH_ROW_ACTION),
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
    #[cfg(any(test, feature = "test-support"))]
    let operation = commit_fault::observe(command.command_id, operation);
    operation.await
}
