//! Core part of `gameplay_transport::connection::serve::wake_exit`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use oteryn_protocol_oteryn::chat::COMMAND_TYPE_CHAT_INTENT;
use oteryn_protocol_oteryn::chat::ChatDisposition;
use oteryn_protocol_oteryn::cyclopedia_character::achievements::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER;
use oteryn_protocol_oteryn::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP;
use oteryn_protocol_oteryn::house_transfer::COMMAND_TYPE_HOUSE_TRANSFER;
use oteryn_protocol_oteryn::house_transfer::HouseTransferRefusal;
use oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT;
use oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT;
use oteryn_protocol_oteryn::pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT;
use oteryn_protocol_oteryn::quick_loot::COMMAND_TYPE_QUICK_LOOT;
use oteryn_protocol_oteryn::quick_loot::COMMAND_TYPE_QUICK_LOOT_V2;
use oteryn_protocol_oteryn::weapon_proficiency_receipt::COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT;

pub enum ParkedCommandExit {
    Reply(CommandStatus, Vec<u8>),
    Step(StepOutcome),
    Moved,
    RecoverReceipt,
    Unregistered,
}

pub fn unissued_refusal(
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

pub fn discarded_guard_refusal(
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
