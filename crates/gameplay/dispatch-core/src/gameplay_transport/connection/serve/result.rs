//! Core part of `gameplay_transport::connection::serve::result`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use oteryn_protocol_oteryn::actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
use oteryn_protocol_oteryn::refusal_detail::append_refusal_detail;

/// Preserve the selected command's refusal format when its owner was never called.
pub fn unavailable_payload(
    command_type: u32,
    selected: SelectedCapabilities,
) -> Result<Vec<u8>, ServeEnd> {
    let command_selected = selected.command_selected(command_type);
    if let Some(payload) = super::house_transfer::refusal_payload(
        command_type,
        command_selected,
        CommandStatus::Rejected,
        &[],
    ) {
        return Ok(payload.to_vec());
    }
    if !command_selected {
        return Ok(Vec::new());
    }
    let payload = match command_type {
        kind if crate::gameplay_transport::item_forge::is_command(kind)
            && selected
                .contains(oteryn_protocol_oteryn::refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1) =>
        {
            oteryn_protocol_oteryn::item_forge::RefusalReason::Busy
                .encode()
                .to_vec()
        }
        COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT => {
            encode_spell_cast_result(SpellCastDisposition::Rejected)
        }
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT => {
            let disposition = StepDisposition::Rejected;
            let mut payload = encode_step_outcome(&selected.to_vec(), disposition, 0);
            append_refusal_detail(
                &mut payload,
                &selected.to_vec(),
                RefusalDetail::of_step(disposition),
            );
            payload
        }
        oteryn_protocol_oteryn::capability_tables::COMMAND_TYPE_ITEM_LOOK_INTENT => {
            encode_item_look_result_for(
                &ItemLookResult::Refused(ItemLookRefusal::NotAvailable),
                ItemLookSelection {
                    extended: selected.contains(CAPABILITY_ITEM_LOOK_V1),
                },
            )
            .map_err(|_| ServeEnd::Disconnected)?
        }
        // A Rejected status pairs only with the Rejected disposition (session check_status_pairing).
        oteryn_protocol_oteryn::chat::COMMAND_TYPE_CHAT_INTENT => {
            encode_chat_intent_result(&ChatIntentResult {
                disposition: oteryn_protocol_oteryn::chat::ChatDisposition::Rejected,
                wait_seconds: 0,
            })
            .map_err(|_| ServeEnd::Disconnected)?
        }
        oteryn_protocol_oteryn::pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT => {
            encode_attack_intent_result(AttackIntentDisposition::Rejected)
        }
        oteryn_protocol_oteryn::daily_boost::COMMAND_TYPE_DAILY_BOOST_QUERY
        | oteryn_protocol_oteryn::party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY => {
            oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL.to_vec()
        }
        oteryn_protocol_oteryn::appearance::COMMAND_TYPE_APPEARANCE_CHANGE
            if selected.contains(oteryn_protocol_oteryn::appearance::CAPABILITY_APPEARANCE_V1) =>
        {
            appearance_change::result(oteryn_protocol_oteryn::appearance::ChangeResult::Rejected)
                .ok_or(ServeEnd::Disconnected)?
                .1
        }
        oteryn_protocol_oteryn::server_modal::COMMAND_TYPE_SERVER_MODAL_QUERY => {
            oteryn_protocol_oteryn::server_modal::Reply::None
                .encode()
                .map_err(|_| ServeEnd::Disconnected)?
        }
        oteryn_protocol_oteryn::npc_service::COMMAND_TYPE_NPC_TALK_INTENT => {
            encode_npc_intent_result(NpcIntentDisposition::Rejected)
        }
        _ => Vec::new(),
    };
    Ok(payload)
}
