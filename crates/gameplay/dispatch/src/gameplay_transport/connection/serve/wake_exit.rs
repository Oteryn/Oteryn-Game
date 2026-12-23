//! Terminal resolution shared by Channel and House command reservations.
use super::*;
use crate::gameplay_transport::WriteState;
use oteryn_protocol_oteryn::{
    ClientCommandView,
    chat::{COMMAND_TYPE_CHAT_INTENT, ChatDisposition},
    cyclopedia_character::achievements::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER,
    forge_world_open::COMMAND_TYPE_FORGE_WORLD_OPEN,
    hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP,
    house_transfer::{COMMAND_TYPE_HOUSE_TRANSFER, HouseTransferRefusal},
    item_view::COMMAND_TYPE_ITEM_MOVE_INTENT,
    logout::COMMAND_TYPE_LOGOUT_INTENT,
    pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
    quick_loot::{COMMAND_TYPE_QUICK_LOOT, COMMAND_TYPE_QUICK_LOOT_V2},
    weapon_proficiency_receipt::COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT,
    world_object::COMMAND_TYPE_USE_INTENT,
};

pub(crate) enum ParkedCommandExit {
    Reply(CommandStatus, Vec<u8>),
    Step(StepOutcome),
    Moved,
    RecoverReceipt,
    Unregistered,
}

/// The shared guard can park every incoming command. Commands with a mechanic
/// refusal use its codec; all other IDs have a Foundation rejection.
pub(crate) fn reject_parked_command(
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
    state: WriteState,
    channel_step_expiry: bool,
) -> Result<ParkedCommandExit, &'static str> {
    let selected = admitted.continuity.selected_capabilities;
    let command_type = command.command_type;
    match state {
        // A receipt or an acknowledged writer establishes Moved before
        // projection and other post-commit work can time out.
        WriteState::Committed(())
            if matches!(
                command_type,
                COMMAND_TYPE_ITEM_MOVE_INTENT | COMMAND_TYPE_HOTKEY_EQUIP
            ) =>
        {
            return Ok(ParkedCommandExit::Moved);
        }
        WriteState::IssuedUnknown(pending) => {
            if !pending.matches(admitted.game_session_id, command) {
                return Err("command_receipt_identity_mismatch");
            }
            return Ok(ParkedCommandExit::RecoverReceipt);
        }
        WriteState::Committed(()) => {
            // The protocol has no terminal status for an uncertain write.
            return Ok(ParkedCommandExit::RecoverReceipt);
        }
        WriteState::ReceiptReadFailed(
            crate::gameplay_transport::ReceiptReadFailure::RetainedOwner,
        ) => {
            return Ok(ParkedCommandExit::RecoverReceipt);
        }
        WriteState::ReceiptReadFailed(_)
            if command_type == COMMAND_TYPE_ITEM_MOVE_INTENT
                && admitted.item_fence.is_some_and(|fence| {
                    matches!(
                        fence.runtime_scope,
                        crate::foundation::RuntimeScopeRefV1::Instance { .. }
                    )
                }) =>
        {
            // Command 9 can have several receipt owners in a House.
            return Ok(ParkedCommandExit::RecoverReceipt);
        }
        WriteState::NotIssued | WriteState::ReceiptReadFailed(_) => {}
    }
    if super::command::store_prewrite_command(command_type) {
        return Ok(ParkedCommandExit::Reply(
            CommandStatus::Rejected,
            store_read_refusal_payload(admitted, command_type, state),
        ));
    }
    if routing::npc_trade::packed_command(&selected, command) {
        let (status, payload) = packed_trade_rejection();
        return Ok(ParkedCommandExit::Reply(status, payload));
    }
    if command_type == COMMAND_TYPE_FORGE_WORLD_OPEN {
        return Ok(
            match routing::forge_world_open::refusal_status(*admitted, command.payload) {
                Some(status) => {
                    ParkedCommandExit::Reply(CommandStatus::Accepted, status.encode().to_vec())
                }
                None => ParkedCommandExit::Unregistered,
            },
        );
    }
    unissued_refusal(selected, command_type, channel_step_expiry)
}

pub(super) fn store_read_refusal_payload(
    admitted: &AdmittedSession,
    command_type: u32,
    state: WriteState,
) -> Vec<u8> {
    use oteryn_protocol_oteryn::{refusal_detail::RefusalDetail, store};
    if matches!(state, WriteState::ReceiptReadFailed(_))
        && matches!(
            command_type,
            store::COMMAND_TYPE_STORE_CATALOGUE_PAGE
                | store::browse::COMMAND_TYPE
                | store::browse::COMMAND_TYPE_RECENT
        )
    {
        crate::gameplay_transport::store::refused(*admitted, RefusalDetail::Unavailable).1
    } else {
        Vec::new()
    }
}

fn unissued_refusal(
    selected: SelectedCapabilities,
    command_type: u32,
    channel_step_expiry: bool,
) -> Result<ParkedCommandExit, &'static str> {
    use oteryn_protocol_oteryn::house_podium::{COMMAND_PROJECTION, COMMAND_QUERY};
    if !selected.command_selected(command_type) && command_type != COMMAND_TYPE_HOUSE_TRANSFER {
        return Ok(ParkedCommandExit::Reply(
            CommandStatus::Rejected,
            Vec::new(),
        ));
    }
    Ok(match command_type {
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT if channel_step_expiry => {
            ParkedCommandExit::Step(StepOutcome::too_early())
        }
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT => ParkedCommandExit::Step(StepOutcome::rejected()),
        COMMAND_TYPE_ITEM_MOVE_INTENT | COMMAND_TYPE_HOTKEY_EQUIP => {
            let payload = oteryn_protocol_oteryn::item_view::encode_item_move_result_for(
                ItemMoveOutcome::Rejected,
                ItemMoveSelection {
                    equip_drop: selected.contains(CAPABILITY_ITEM_EQUIP_DROP_V1),
                    world_interaction: selected.contains(CAPABILITY_WORLD_INTERACTION_V1),
                    ..ItemMoveSelection::default()
                },
            )
            .map_err(|_| "item_move_refusal_encoding")?;
            ParkedCommandExit::Reply(CommandStatus::Rejected, payload)
        }
        COMMAND_TYPE_HOUSE_TRANSFER => ParkedCommandExit::Reply(
            CommandStatus::Rejected,
            if selected.command_selected(command_type) {
                HouseTransferRefusal::Unavailable
            } else {
                HouseTransferRefusal::CapabilityRequired
            }
            .encode()
            .to_vec(),
        ),
        // These reads use an empty Foundation rejection when their owner cannot run.
        COMMAND_QUERY
        | COMMAND_PROJECTION
        | COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT
        | COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER => {
            ParkedCommandExit::Reply(CommandStatus::Rejected, Vec::new())
        }
        // Quick Loot uses an empty Foundation rejection before issuing a write.
        COMMAND_TYPE_QUICK_LOOT | COMMAND_TYPE_QUICK_LOOT_V2 => {
            ParkedCommandExit::Reply(CommandStatus::Rejected, Vec::new())
        }
        command_type if integrity::has_typed_guard_refusal(command_type) => {
            match integrity::refusal(&selected, command_type) {
                Dispatch::Reply(status, payload) => ParkedCommandExit::Reply(status, payload),
                _ => ParkedCommandExit::Reply(CommandStatus::Rejected, Vec::new()),
            }
        }
        COMMAND_TYPE_LOGOUT_INTENT => ParkedCommandExit::Reply(
            CommandStatus::Rejected,
            encode_logout_result(LogoutResult::Busy).map_err(|_| "logout_refusal_encoding")?,
        ),
        COMMAND_TYPE_CHAT_INTENT => ParkedCommandExit::Reply(
            CommandStatus::Rejected,
            oteryn_protocol_oteryn::chat::encode_chat_intent_result(&ChatIntentResult {
                disposition: ChatDisposition::Rejected,
                wait_seconds: 0,
            })
            .map_err(|_| "chat_refusal_encoding")?,
        ),
        // A peer without command refusal details keeps the generic busy refusal.
        oteryn_protocol_oteryn::house::COMMAND_TYPE_GUILDHALL_LEADERSHIP
            if !oteryn_protocol_oteryn::refusal_detail::command_refusal_detail_selected(
                &selected.to_vec(),
            ) =>
        {
            ParkedCommandExit::Unregistered
        }
        oteryn_protocol_oteryn::attack::COMMAND_TYPE_ATTACK_TARGET_INTENT
        | oteryn_protocol_oteryn::house::COMMAND_TYPE_GUILDHALL_LEADERSHIP
        | COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT => {
            use oteryn_protocol_oteryn::{
                attack::{AttackIntentDisposition, encode_attack_intent_result},
                refusal_detail::{RefusalDetail, append_command_refusal_detail},
            };
            let mut payload = if command_type == COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT {
                encode_attack_intent_result(AttackIntentDisposition::Rejected)
            } else {
                Vec::new()
            };
            append_command_refusal_detail(&mut payload, &selected.to_vec(), RefusalDetail::Busy);
            ParkedCommandExit::Reply(CommandStatus::Rejected, payload)
        }
        oteryn_protocol_oteryn::daily_boost::COMMAND_TYPE_DAILY_BOOST_QUERY
        | oteryn_protocol_oteryn::party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY => {
            ParkedCommandExit::Reply(
                CommandStatus::Rejected,
                oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL.to_vec(),
            )
        }
        oteryn_protocol_oteryn::appearance::COMMAND_TYPE_APPEARANCE_CHANGE
        | oteryn_protocol_oteryn::npc_service::COMMAND_TYPE_NPC_TALK_INTENT => {
            let payload = super::result::unavailable_payload(command_type, selected)
                .map_err(|_| "command_refusal_encoding")?;
            ParkedCommandExit::Reply(CommandStatus::Rejected, payload)
        }
        _ => ParkedCommandExit::Unregistered,
    })
}

pub(crate) fn discarded_guard_refusal(
    selected: SelectedCapabilities,
    command_type: u32,
    stash_page: Option<u32>,
) -> Option<(CommandStatus, Vec<u8>)> {
    if let Some(page) = stash_page {
        use crate::gameplay_transport::stash::{encode_command_reply, rejected_reply};
        return encode_command_reply(&rejected_reply(page)).ok();
    }
    match unissued_refusal(selected, command_type, false) {
        Ok(ParkedCommandExit::Reply(status, payload)) => Some((status, payload)),
        Ok(ParkedCommandExit::Unregistered) => Some((CommandStatus::Rejected, Vec::new())),
        Ok(_) | Err(_) => None,
    }
}

pub(super) fn resolve(
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
    state: WriteState,
    channel_step_expiry: bool,
    item_view: Option<&mut SessionItemView>,
) -> Result<Dispatch, ServeEnd> {
    if state.is_not_issued() {
        // The client sees a refusal without a reason, so name the command here.
        crate::gameplay_transport::operator_event(&format!(
            "event=command_unserved command_type={} command_id={}",
            command.command_type, command.command_id
        ));
    }
    if command.command_type == oteryn_protocol_oteryn::stash::COMMAND_TYPE_STASH_INTENT
        && matches!(
            state,
            WriteState::NotIssued
                | WriteState::ReceiptReadFailed(
                    crate::gameplay_transport::ReceiptReadFailure::Unavailable
                        | crate::gameplay_transport::ReceiptReadFailure::Deadline
                )
        )
        && admitted
            .continuity
            .selected_capabilities
            .command_selected(command.command_type)
    {
        let page = oteryn_protocol_oteryn::stash::decode_stash_query(command.payload)
            .map_or(0, |(intent, _)| intent.page);
        return Ok(Dispatch::Stash(
            crate::gameplay_transport::stash::rejected_reply(page),
        ));
    }
    let exit = super::reject_parked_command(admitted, command, state, channel_step_expiry)
        .map_err(ServeEnd::ControlLost)?;
    Ok(match exit {
        ParkedCommandExit::Reply(status, payload) => Dispatch::Reply(status, payload),
        ParkedCommandExit::Step(step) => Dispatch::Step(step, 0),
        ParkedCommandExit::Moved => {
            if let Some(view) = item_view {
                view.defer_move_projection();
            }
            Dispatch::ItemMove(ItemMoveOutcome::Moved, Vec::new(), None)
        }
        ParkedCommandExit::RecoverReceipt => {
            return Err(ServeEnd::CommandRecovery("command_receipt_unresolved"));
        }
        ParkedCommandExit::Unregistered => Dispatch::Unregistered,
    })
}

/// Normalize a route that preserved the command but could not finish its
/// current turn. Both serve loops send the result through their usual sequence.
pub(super) fn finish(
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
    result: Dispatch,
    write: WriteState,
    item_view: Option<&mut SessionItemView>,
    commands: Option<&crate::gameplay_transport::session_ingress::SessionCommandStream>,
) -> Result<Dispatch, ServeEnd> {
    if command.command_type == COMMAND_TYPE_USE_INTENT
        && match write {
            WriteState::IssuedUnknown(pending) => {
                pending.matches(admitted.game_session_id, command)
            }
            WriteState::ReceiptReadFailed(_) => true,
            _ => false,
        }
        && let Dispatch::Use(ref outcome) = result
        && commands
            .is_some_and(|commands| commands.has_proven_item_use(command, outcome.disposition))
    {
        // The owner handed this exact original's result to the live ingress.
        // The earlier issuance marker no longer requires command recovery.
        return Ok(result);
    }
    match result {
        Dispatch::Interrupted(state) => {
            resolve(admitted, command, write.observe(state), false, item_view)
        }
        // A redispatch can hit a stale source or a preflight refusal before it
        // can establish the pickup receipt. Keep the original reservation.
        _ if (command.command_type == COMMAND_TYPE_ITEM_MOVE_INTENT
            && matches!(write, WriteState::IssuedUnknown(_)))
            || (command.command_type == COMMAND_TYPE_USE_INTENT
                && matches!(
                    write,
                    WriteState::IssuedUnknown(_) | WriteState::ReceiptReadFailed(_)
                )) =>
        {
            resolve(admitted, command, write, false, item_view)
        }
        result => Ok(result),
    }
}
