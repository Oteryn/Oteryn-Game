//! Existing bounded native reply payloads; House custody changes no wire format.
use super::*;
use oteryn_protocol_oteryn::refusal_detail::{
    RefusalDetail, append_refusal_detail, append_use_refusal_detail,
};

pub(in super::super) fn result(
    selected: SelectedCapabilities,
    dispatch: &Dispatch,
) -> Result<(CommandStatus, Vec<u8>), ServeEnd> {
    let detail = |mut payload: Vec<u8>, detail| {
        append_refusal_detail(&mut payload, &selected.to_vec(), detail);
        payload
    };
    Ok(match dispatch {
        Dispatch::ServerModal(
            crate::gameplay_transport::server_modal::ServerModalOutcome::Reply(payload)
            | crate::gameplay_transport::server_modal::ServerModalOutcome::LoggedOut(payload),
        ) => (CommandStatus::Accepted, payload.clone()),
        Dispatch::ServerModal(
            crate::gameplay_transport::server_modal::ServerModalOutcome::Unavailable
            | crate::gameplay_transport::server_modal::ServerModalOutcome::Receipt(_),
        ) => {
            return Err(ServeEnd::Disconnected);
        }
        Dispatch::Logout(result) => (
            if result.is_rejected() {
                CommandStatus::Rejected
            } else {
                CommandStatus::Accepted
            },
            encode_logout_result(*result).map_err(|_| ServeEnd::Disconnected)?,
        ),
        Dispatch::NoLogout => (
            CommandStatus::Rejected,
            encode_logout_result(LogoutResult::Busy).map_err(|_| ServeEnd::Disconnected)?,
        ),
        Dispatch::Step(outcome, wait) => (
            if matches!(
                outcome.disposition,
                StepDisposition::Rejected | StepDisposition::TooEarly
            ) {
                CommandStatus::Rejected
            } else {
                CommandStatus::Accepted
            },
            detail(
                encode_step_outcome(&selected.to_vec(), outcome.disposition, *wait),
                RefusalDetail::of_step(outcome.disposition),
            ),
        ),
        Dispatch::Guild(payload) | Dispatch::House(Some(payload)) => {
            (CommandStatus::Accepted, payload.clone())
        }
        Dispatch::Reply(status, payload) | Dispatch::NpcShop(status, payload, _, _) => {
            (*status, payload.clone())
        }
        Dispatch::Use(outcome) => {
            let (disposition, gate) = negotiated_use_disposition(
                UseCapabilities {
                    item_use: selected.contains(CAPABILITY_ITEM_USE_V1),
                    world_interaction: selected.contains(CAPABILITY_WORLD_INTERACTION_V1),
                    rune_use: selected.contains(CAPABILITY_RUNE_USE_V1),
                },
                outcome.disposition,
                outcome.gate_message_id,
            );
            let mut payload =
                oteryn_protocol_oteryn::world_object::encode_use_result_with_utterance(
                    disposition,
                    gate,
                    outcome.potion_utterance.filter(|_| {
                        selected.contains(
                            oteryn_protocol_oteryn::world_object::CAPABILITY_POTION_UTTERANCE_V1,
                        )
                    }),
                )
                .map_err(|_| ServeEnd::Disconnected)?;
            append_use_refusal_detail(
                &mut payload,
                &selected.to_vec(),
                outcome.disposition,
                outcome.refusal_detail,
            );
            (
                if disposition == UseDisposition::Rejected {
                    CommandStatus::Rejected
                } else {
                    CommandStatus::Accepted
                },
                payload,
            )
        }
        Dispatch::UseItem(decision, _) => {
            let disposition = match decision {
                OpenDecision::Open => UseDisposition::Committed,
                OpenDecision::Rejected => UseDisposition::Rejected,
                OpenDecision::TooFar => UseDisposition::TooFar,
                OpenDecision::StaleState => UseDisposition::StaleState,
                OpenDecision::NothingToUse => UseDisposition::NothingToUse,
            };
            (
                if disposition == UseDisposition::Rejected {
                    CommandStatus::Rejected
                } else {
                    CommandStatus::Accepted
                },
                detail(
                    encode_use_result(disposition).map_err(|_| ServeEnd::Disconnected)?,
                    RefusalDetail::of_use(disposition),
                ),
            )
        }
        Dispatch::ItemMove(outcome, _, refusal) => (
            CommandStatus::Accepted,
            detail(
                encode_item_move_result_for(
                    *outcome,
                    ItemMoveSelection {
                        equip_drop: selected.contains(CAPABILITY_ITEM_EQUIP_DROP_V1),
                        world_interaction: selected.contains(CAPABILITY_WORLD_INTERACTION_V1),
                        ..ItemMoveSelection::default()
                    },
                )
                .map_err(|_| ServeEnd::Disconnected)?,
                refusal.or(RefusalDetail::of_item_move(*outcome)),
            ),
        ),
        Dispatch::ContainerPage(page, _) => (CommandStatus::Accepted, page.encode().to_vec()),
        Dispatch::ContainerView(outcome, _) => (
            CommandStatus::Accepted,
            encode_container_view_result(*outcome),
        ),
        Dispatch::Npc(disposition, _, _) | Dispatch::NpcTrade(disposition, _, _) => (
            if *disposition == NpcIntentDisposition::Rejected {
                CommandStatus::Rejected
            } else {
                CommandStatus::Accepted
            },
            encode_npc_intent_result(*disposition),
        ),
        Dispatch::Stash(reply) => crate::gameplay_transport::stash::encode_command_reply(reply)
            .map_err(|_| ServeEnd::Disconnected)?,
        Dispatch::Unregistered => (CommandStatus::Rejected, Vec::new()),
        _ => return Err(ServeEnd::Disconnected),
    })
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use crate::gameplay_transport::server_modal::ServerModalOutcome;
    use oteryn_protocol_oteryn::server_modal::{Answer, Reply};

    #[test]
    fn server_modal_house_reply_keeps_terminal_receipt_and_unknown_close() -> Result<(), String> {
        let selected = SelectedCapabilities::select(&[], &[]).ok_or("empty selection")?;
        let answer = Answer {
            dialog_id: 1,
            button_id: 1,
            choice_id: Some(6),
        };
        let bytes = Reply::AnsweredAndLoggedOut(answer).encode()?;
        let (status, payload) = result(
            selected,
            &Dispatch::ServerModal(ServerModalOutcome::LoggedOut(bytes.clone())),
        )
        .map_err(|_| "terminal receipt must encode")?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            payload, bytes,
            "terminal acknowledgement retains the modal codec"
        );
        assert!(
            matches!(
                result(
                    selected,
                    &Dispatch::ServerModal(ServerModalOutcome::Unavailable)
                ),
                Err(ServeEnd::Disconnected)
            ),
            "uncertain durable completion cannot become a refusal or success receipt"
        );
        Ok(())
    }
}
