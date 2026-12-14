//! Result bodies the session checks before a panel consumes them. A body its handler
//! cannot read is malformed, so the session stops instead of showing generic feedback.
use oteryn_protocol_oteryn::{
    CommandStatus, actor_motion, attack, pvp_expert, refusal_detail, store::browse,
};

/// Only the existing movement and item result contracts used field 15 before capability 744.
pub(super) fn refusal_detail(
    command_type: u32,
    payload: &[u8],
    selected: &[u32],
) -> Result<(), oteryn_protocol_oteryn::charm_progression::CyclopediaWireError> {
    use oteryn_protocol_oteryn::{hotkey_equip, item_view, world_object, world_spatial};
    if matches!(
        command_type,
        world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
            | world_object::COMMAND_TYPE_USE_INTENT
            | item_view::COMMAND_TYPE_ITEM_MOVE_INTENT
            | hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP
    ) {
        refusal_detail::check_negotiated_refusal_detail(payload, selected)
    } else {
        refusal_detail::check_negotiated_command_refusal_detail(payload, selected)
    }
}

/// Whether a correlated result for `command_type` has a body its client handler can read.
pub(super) fn conforms(
    command_type: u32,
    status: CommandStatus,
    payload: &[u8],
    selected_capabilities: &[u32],
) -> bool {
    if status == CommandStatus::DuplicateOutcomeExpired {
        return true;
    }
    let detailed = refusal_detail::command_refusal_detail_selected(selected_capabilities);
    match command_type {
        // The mount result has no body; a refusal may carry only a negotiated detail.
        actor_motion::COMMAND_TYPE_MOUNT => {
            split(payload, detailed).is_some_and(|(body, _)| body.is_empty())
        }
        pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT => {
            split(payload, detailed).is_some_and(|(body, detail)| {
                let refused = matches!(
                    status,
                    CommandStatus::Rejected | CommandStatus::DuplicateReplay
                );
                (refused && body.is_empty())
                    || attack::decode_attack_intent_result(body).is_ok_and(|disposition| {
                        let rejected = disposition == attack::AttackIntentDisposition::Rejected;
                        (detail.is_none() || rejected)
                            && (status != CommandStatus::Rejected || rejected)
                    })
            })
        }
        browse::COMMAND_TYPE_BANNERS => {
            status == CommandStatus::Rejected || browse::Banners::decode(payload).is_ok()
        }
        _ => true,
    }
}

/// The body before a negotiated detail; without 744 the whole payload is the body.
fn split(payload: &[u8], detailed: bool) -> Option<(&[u8], Option<refusal_detail::RefusalDetail>)> {
    if detailed {
        refusal_detail::split_command_refusal_detail(payload).ok()
    } else {
        Some((payload, None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NATIVE: &[u32] = &[
        refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1,
        refusal_detail::CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
    ];

    #[test]
    fn mount_result_body_must_be_empty() {
        let mount = actor_motion::COMMAND_TYPE_MOUNT;
        assert!(conforms(mount, CommandStatus::Accepted, &[], &[]));
        assert!(!conforms(mount, CommandStatus::Accepted, &[1], &[]));
        assert!(!conforms(
            mount,
            CommandStatus::Rejected,
            &[0x78, 0x0e],
            &[]
        ));
        assert!(conforms(
            mount,
            CommandStatus::Rejected,
            &[0x78, 0x0e],
            NATIVE
        ));
        assert!(!conforms(
            mount,
            CommandStatus::Rejected,
            &[0x78, 0x7f],
            NATIVE
        ));
        assert!(!conforms(
            mount,
            CommandStatus::Rejected,
            &[0x08, 0x01, 0x78, 0x0e],
            NATIVE
        ));
    }

    #[test]
    fn expert_fight_mode_result_must_decode() {
        let expert = pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT;
        assert!(conforms(expert, CommandStatus::Rejected, &[], &[]));
        assert!(!conforms(
            expert,
            CommandStatus::Accepted,
            &[0xff, 0xff],
            &[]
        ));
        assert!(!conforms(
            expert,
            CommandStatus::Rejected,
            &[0x78, 0x7f],
            NATIVE
        ));
        assert!(conforms(
            expert,
            CommandStatus::Rejected,
            &[0x78, 0x0a],
            NATIVE
        ));
    }

    #[test]
    fn store_banners_reply_must_decode() {
        let banners = browse::COMMAND_TYPE_BANNERS;
        assert!(!conforms(banners, CommandStatus::Accepted, &[0xff], &[]));
        assert!(!conforms(
            banners,
            CommandStatus::DuplicateReplay,
            &[0xff],
            &[]
        ));
        assert!(conforms(banners, CommandStatus::Rejected, &[], &[]));
    }
}
