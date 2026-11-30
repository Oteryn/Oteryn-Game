//! Encode the command result without changing dispositions or payload bytes.
//! PARITY-REFUSAL-DETAIL-1: under capability 66 a refused step, use or item move appends its
//! refusal detail (field 15); without it every payload keeps its bytes.

use super::*;
use oteryn_protocol_oteryn::refusal_detail::{RefusalDetail, append_refusal_detail};

/// `payload` with the refusal detail the session selected capability 66 for.
fn detailed(session: &ServeState, mut payload: Vec<u8>, detail: Option<RefusalDetail>) -> Vec<u8> {
    append_refusal_detail(
        &mut payload,
        session.selected_capabilities.as_slice(),
        detail,
    );
    payload
}

pub(super) fn encode(
    session: &mut ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    dispatch: &mut Dispatch,
) -> Result<Vec<u8>, ServeEnd> {
    session.integrity.observe(dispatch);
    inventory_capacity::reread_after_command(session, command.command_type, dispatch);
    let (status, result_payload) = match dispatch {
        Dispatch::ServerModal(
            crate::gameplay_transport::server_modal::ServerModalOutcome::Reply(payload)
            | crate::gameplay_transport::server_modal::ServerModalOutcome::LoggedOut(payload),
        ) => (CommandStatus::Accepted, payload.clone()),
        Dispatch::ServerModal(
            crate::gameplay_transport::server_modal::ServerModalOutcome::Unavailable,
        ) => {
            return Err(command::disconnected(
                "result.encode.modal_unavailable",
                "unavailable",
            ));
        }
        Dispatch::Vip(Some(payload)) => (CommandStatus::Accepted, payload.clone()),
        Dispatch::Vip(None) => {
            return Err(command::disconnected("result.encode.vip_none", "none"));
        }
        Dispatch::House(Some(payload)) => (CommandStatus::Accepted, payload.clone()),
        Dispatch::House(None) => {
            return Err(command::disconnected("result.encode.house_none", "none"));
        }
        Dispatch::Training(result) => {
            let payload = oteryn_protocol_oteryn::loop_training::encode_training_result(*result)
                .map_err(|error| {
                    command::disconnected(
                        "result.encode.training_payload",
                        format_args!("{error:?}"),
                    )
                })?;
            (
                if result.disposition == 4 {
                    CommandStatus::Rejected
                } else {
                    CommandStatus::Accepted
                },
                payload,
            )
        }
        Dispatch::Appearance(Some(result)) => match appearance_change::result(*result) {
            Some(result) => result,
            None => {
                return Err(command::disconnected(
                    "result.encode.appearance_payload",
                    "none",
                ));
            }
        },
        Dispatch::Appearance(None) => {
            return Err(command::disconnected(
                "result.encode.appearance_none",
                "none",
            ));
        }
        Dispatch::Step(outcome, step_wait_ms) => (
            if matches!(
                outcome.disposition,
                StepDisposition::Rejected | StepDisposition::TooEarly
            ) {
                CommandStatus::Rejected
            } else {
                CommandStatus::Accepted
            },
            detailed(
                session,
                encode_step_outcome(
                    session.selected_capabilities.as_slice(),
                    outcome.disposition,
                    if session.step_wait_receipts {
                        *step_wait_ms
                    } else {
                        0
                    },
                ),
                RefusalDetail::of_step(outcome.disposition),
            ),
        ),
        Dispatch::Use(outcome) => {
            let (disposition, gate_message_id) = negotiated_use_disposition(
                UseCapabilities {
                    item_use: session
                        .selected_capabilities
                        .contains(CAPABILITY_ITEM_USE_V1),
                    world_interaction: session
                        .selected_capabilities
                        .contains(CAPABILITY_WORLD_INTERACTION_V1),
                    rune_use: session
                        .selected_capabilities
                        .contains(CAPABILITY_RUNE_USE_V1),
                },
                outcome.disposition,
                outcome.gate_message_id,
            );
            use oteryn_protocol_oteryn::world_object::{
                CAPABILITY_GAMEPLAY_OCCURRENCES_V1, CAPABILITY_POTION_UTTERANCE_V1,
                COMMAND_TYPE_USE_INTENT, encode_use_result_with_utterance,
                encode_use_reward_result,
            };
            let payload = if command.command_type == COMMAND_TYPE_USE_INTENT
                && session
                    .selected_capabilities
                    .contains(CAPABILITY_GAMEPLAY_OCCURRENCES_V1)
                && disposition == UseDisposition::Committed
                && let Some(occurrence) = outcome.reward_granted
            {
                encode_use_reward_result(occurrence)
            } else {
                encode_use_result_with_utterance(
                    disposition,
                    gate_message_id,
                    outcome.potion_utterance.filter(|_| {
                        session
                            .selected_capabilities
                            .contains(CAPABILITY_POTION_UTTERANCE_V1)
                    }),
                )
            };
            (
                if disposition == UseDisposition::Rejected {
                    CommandStatus::Rejected
                } else {
                    CommandStatus::Accepted
                },
                detailed(
                    session,
                    payload.unwrap_or_else(|_| {
                        encode_use_result(UseDisposition::Rejected).unwrap_or_default()
                    }),
                    outcome
                        .refusal_detail
                        .or(RefusalDetail::of_use(outcome.disposition)),
                ),
            )
        }
        Dispatch::ParameterSpell(outcome, payload) => (
            if outcome.disposition == SpellCastDisposition::Rejected {
                CommandStatus::Rejected
            } else {
                CommandStatus::Accepted
            },
            std::mem::take(payload),
        ),
        Dispatch::Spell(outcome) => (
            if outcome.disposition == SpellCastDisposition::Rejected {
                CommandStatus::Rejected
            } else {
                CommandStatus::Accepted
            },
            encode_spell_cast_result(outcome.disposition),
        ),
        Dispatch::UseItem(decision, _) => {
            let (disposition, refusal) = match decision {
                OpenDecision::Open => (UseDisposition::Committed, None),
                OpenDecision::TooFar => (
                    UseDisposition::TooFar,
                    Some(("item_use_refused", "out_of_reach")),
                ),
                OpenDecision::StaleState => (
                    UseDisposition::StaleState,
                    Some(("item_use_stale", "target_stale")),
                ),
                OpenDecision::NothingToUse => (
                    UseDisposition::NothingToUse,
                    Some(("item_use_refused", "nothing_to_use")),
                ),
            };
            if let Some((event, reason)) = refusal {
                operator_event(&format!(
                    "event={event} source={}:{} command_id={} server_sequence={} disposition={disposition:?} reason={reason}",
                    file!(),
                    line!(),
                    command.command_id,
                    session.sequence,
                ));
            }
            (
                CommandStatus::Accepted,
                detailed(
                    session,
                    encode_use_result(disposition).unwrap_or_default(),
                    RefusalDetail::of_use(disposition),
                ),
            )
        }
        Dispatch::CarriedBatch(reply) => (CommandStatus::Accepted, reply.encode().to_vec()),
        Dispatch::ContainerSort(_) => (CommandStatus::Accepted, vec![1]),
        Dispatch::ContainerPage(page, _) => (CommandStatus::Accepted, page.encode().to_vec()),
        Dispatch::ContainerView(outcome, _) => (
            CommandStatus::Accepted,
            encode_container_view_result(*outcome),
        ),
        Dispatch::Stash(reply) => {
            let payload =
                oteryn_protocol_oteryn::stash::encode_stash_reply(reply).map_err(|error| {
                    command::disconnected("result.encode.stash_payload", format_args!("{error:?}"))
                })?;
            // Validate the complete native result at its production wire boundary.
            let decoded =
                oteryn_protocol_oteryn::stash::decode_stash_reply(&payload).map_err(|error| {
                    command::disconnected("result.encode.decode_stash", format_args!("{error:?}"))
                })?;
            if &decoded != reply {
                return Err(command::disconnected(
                    "result.encode.stash_round_trip",
                    "mismatch",
                ));
            }
            (CommandStatus::Accepted, payload)
        }
        Dispatch::Depot(reply) => {
            let payload =
                oteryn_protocol_oteryn::depot::encode_depot_reply(reply).map_err(|error| {
                    command::disconnected("result.encode.depot_payload", format_args!("{error:?}"))
                })?;
            (CommandStatus::Accepted, payload)
        }
        Dispatch::ItemMove(outcome, _, detail) => {
            let payload = encode_item_move_result_for(
                *outcome,
                ItemMoveSelection {
                    equip_drop: session
                        .selected_capabilities
                        .contains(CAPABILITY_ITEM_EQUIP_DROP_V1),
                    world_interaction: session
                        .selected_capabilities
                        .contains(CAPABILITY_WORLD_INTERACTION_V1),
                    ..ItemMoveSelection::default()
                },
            )
            .map_err(|error| {
                command::disconnected("result.encode.item_move_payload", format_args!("{error:?}"))
            })?;
            (
                CommandStatus::Accepted,
                detailed(
                    session,
                    payload,
                    detail.or(RefusalDetail::of_item_move(*outcome)),
                ),
            )
        }
        Dispatch::Look(result, selection) => {
            let payload = encode_item_look_result_for(result, *selection).map_err(|error| {
                command::disconnected("result.encode.look_payload", format_args!("{error:?}"))
            })?;
            (CommandStatus::Accepted, payload)
        }
        Dispatch::Reply(status, payload)
            if command.command_type == oteryn_protocol_oteryn::market::COMMAND_TYPE_MARKET
                || command.command_type
                    == oteryn_protocol_oteryn::depot_search::COMMAND_TYPE_DEPOT_SEARCH
                || routing::store::is_committed_claim(command.command_type, *status, payload)
                || (*status == CommandStatus::Accepted
                    && routing::arena_match::is_committed_entry(command, payload)) =>
        {
            (*status, payload.clone())
        }
        Dispatch::Reply(status, payload) => (*status, std::mem::take(payload)),
        Dispatch::NpcShop(status, payload, _, _) => (*status, std::mem::take(payload)),
        Dispatch::QuestLog(_) => (CommandStatus::Accepted, Vec::new()),
        Dispatch::Chat(result, _) => {
            let payload = encode_chat_intent_result(result).map_err(|error| {
                command::disconnected("result.encode.chat_payload", format_args!("{error:?}"))
            })?;
            (
                if result.disposition == oteryn_protocol_oteryn::chat::ChatDisposition::Rejected {
                    CommandStatus::Rejected
                } else {
                    CommandStatus::Accepted
                },
                payload,
            )
        }
        Dispatch::Npc(disposition, _, _) | Dispatch::NpcTrade(disposition, _, _) => (
            if *disposition == NpcIntentDisposition::Rejected {
                CommandStatus::Rejected
            } else {
                CommandStatus::Accepted
            },
            encode_npc_intent_result(*disposition),
        ),
        Dispatch::Attack(disposition) => (
            if *disposition == AttackIntentDisposition::Rejected {
                CommandStatus::Rejected
            } else {
                CommandStatus::Accepted
            },
            encode_attack_intent_result(*disposition),
        ),
        Dispatch::Logout(result) => {
            let payload = encode_logout_result(*result).map_err(|error| {
                command::disconnected("result.encode.logout_payload", format_args!("{error:?}"))
            })?;
            (
                if result.is_rejected() {
                    CommandStatus::Rejected
                } else {
                    CommandStatus::Accepted
                },
                payload,
            )
        }
        Dispatch::NoLogout => (
            CommandStatus::Rejected,
            encode_logout_result(LogoutResult::Busy).map_err(|error| {
                command::disconnected("result.encode.no_logout_payload", format_args!("{error:?}"))
            })?,
        ),
        Dispatch::Achievements(AccountAchievementsReply::Page(payload)) => {
            // The page is written once; move it out instead of copying up to 32 KiB.
            (CommandStatus::Accepted, std::mem::take(payload))
        }
        Dispatch::CharacterInfo(
            crate::gameplay_transport::character_info::CharacterInfoReply::Payload(payload),
        ) => (CommandStatus::Accepted, std::mem::take(payload)),
        Dispatch::CharacterInfo(
            crate::gameplay_transport::character_info::CharacterInfoReply::TitleNotEarned,
        ) => (
            CommandStatus::Rejected,
            oteryn_protocol_oteryn::character_info::TITLE_NOT_EARNED_REFUSAL.to_vec(),
        ),
        Dispatch::CharacterInfo(
            crate::gameplay_transport::character_info::CharacterInfoReply::TitleIneligible(title),
        ) => {
            use oteryn_protocol_oteryn::character_info::{
                CAPABILITY_TITLE_SELECTION_REFUSAL_V1, encode_ineligible_title,
            };
            let payload = if session
                .selected_capabilities
                .contains(CAPABILITY_TITLE_SELECTION_REFUSAL_V1)
            {
                encode_ineligible_title(*title).to_vec()
            } else {
                Vec::new()
            };
            (CommandStatus::Rejected, payload)
        }
        Dispatch::CharacterInfo(
            crate::gameplay_transport::character_info::CharacterInfoReply::Refused(refusal),
        ) => (
            CommandStatus::Rejected,
            if session.selected_capabilities.contains(
                oteryn_protocol_oteryn::character_info::CAPABILITY_CHARACTER_INFO_REFUSAL_V1,
            ) {
                vec![*refusal as u8]
            } else {
                Vec::new()
            },
        ),
        Dispatch::Timed(payload, _) => {
            let (status, payload) = crate::gameplay_transport::timed_item_wire::reply(
                std::mem::take(payload),
                session.selected_capabilities.contains(
                    oteryn_protocol_oteryn::timed_item::CAPABILITY_TIMED_ITEM_REFUSAL_REVISION_V1,
                ),
            )
            .ok_or(ServeEnd::Disconnected)?;
            let status = if status == CommandStatus::Rejected
                && stale_timed_inspection(command.payload, &payload)
            {
                CommandStatus::Accepted
            } else {
                status
            };
            (status, payload)
        }
        Dispatch::Guild(payload) | Dispatch::Highscores(HighscoresReply::Result(payload)) => {
            (CommandStatus::Accepted, std::mem::take(payload))
        }
        // An unavailable input permit can refuse a core STEP before it reaches movement.
        Dispatch::Unregistered if command.command_type == COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT => (
            CommandStatus::Rejected,
            encode_step_outcome(
                session.selected_capabilities.as_slice(),
                StepDisposition::Rejected,
                0,
            ),
        ),
        Dispatch::Unregistered
            if command.command_type
                == oteryn_protocol_oteryn::appearance::COMMAND_TYPE_APPEARANCE_CHANGE
                && session
                    .selected_capabilities
                    .contains(oteryn_protocol_oteryn::appearance::CAPABILITY_APPEARANCE_V1) =>
        {
            match appearance_change::result(
                oteryn_protocol_oteryn::appearance::ChangeResult::Rejected,
            ) {
                Some(result) => result,
                None => {
                    return Err(command::disconnected(
                        "result.encode.appearance_refusal",
                        "none",
                    ));
                }
            }
        }
        Dispatch::Achievements(
            AccountAchievementsReply::Terminal(_) | AccountAchievementsReply::Rejected,
        )
        | Dispatch::CharacterInfo(
            crate::gameplay_transport::character_info::CharacterInfoReply::Rejected
            | crate::gameplay_transport::character_info::CharacterInfoReply::Terminal(_),
        )
        | Dispatch::Highscores(HighscoresReply::Terminal(_) | HighscoresReply::Rejected)
        | Dispatch::Unregistered => (CommandStatus::Rejected, Vec::new()),
    };
    let fallback = super::house_transfer::refusal_payload(
        command.command_type,
        session
            .selected_capabilities
            .command_selected(command.command_type),
        status,
        &result_payload,
    );
    let payload = fallback
        .as_ref()
        .map_or(result_payload.as_slice(), |bytes| bytes.as_slice());
    let result = if let Dispatch::Achievements(AccountAchievementsReply::Terminal(error))
    | Dispatch::Highscores(HighscoresReply::Terminal(error))
    | Dispatch::CharacterInfo(
        crate::gameplay_transport::character_info::CharacterInfoReply::Terminal(error),
    ) = &dispatch
    {
        // Display contract §3.3, §4.3 and HIGHSCORES0 §6: fail closed with the registered
        // operation-terminal error and nothing else.
        encode_command_error_result(
            session.generation,
            session.sequence,
            command.command_id,
            *error,
        )
    } else {
        encode_command_result(
            session.generation,
            session.sequence,
            command.command_id,
            status,
            payload,
        )
    };
    let result = result.map_err(|error| {
        command::disconnected("result.encode.command_result", format_args!("{error:?}"))
    })?;
    use oteryn_protocol_oteryn::npc_service::{
        COMMAND_TYPE_NPC_TALK_INTENT, NpcIntentDisposition, decode_npc_intent_result,
        decode_npc_talk_intent,
    };
    if command.command_type == COMMAND_TYPE_NPC_TALK_INTENT {
        let disposition = decode_npc_intent_result(payload);
        if status != CommandStatus::Accepted || disposition != Ok(NpcIntentDisposition::Ok) {
            let npc = decode_npc_talk_intent(command.payload).map_or_else(
                |_| "malformed".to_owned(),
                |intent| {
                    format!(
                        "{}:{}",
                        crate::gameplay_transport::format_connection_trace(
                            intent.npc_actor.identity
                        ),
                        intent.npc_actor.generation,
                    )
                },
            );
            operator_event(&format!(
                "event=npc_talk_refusal source={}:{} command_id={} server_sequence={} npc={npc} status={status:?} disposition={disposition:?}",
                file!(),
                line!(),
                command.command_id,
                session.sequence,
            ));
        }
    }
    Ok(result)
}

// A decoded read of a missing handle is a typed observation. It has no
// inventory effects, so keep it distinct from the Timed OK check.
fn stale_timed_inspection(intent: &[u8], result: &[u8]) -> bool {
    use oteryn_protocol_oteryn::timed_item::{
        TimedAction, TimedDisposition, decode_timed_item_intent,
        decode_timed_item_result_with_refusal_revision,
    };
    decode_timed_item_intent(intent).is_ok_and(|intent| intent.action == TimedAction::Inspect)
        && decode_timed_item_result_with_refusal_revision(result)
            .is_ok_and(|result| result.disposition == TimedDisposition::Stale)
}
