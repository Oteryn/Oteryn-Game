//! Encode the command result without changing dispositions or payload bytes.
//! PARITY-REFUSAL-DETAIL-1: under capability 66 a refused step, use or item move appends its
//! refusal detail (field 15); without it every payload keeps its bytes.

use super::*;
use oteryn_protocol_oteryn::actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT;
use oteryn_protocol_oteryn::refusal_detail::{
    RefusalDetail, append_command_refusal_detail, append_refusal_detail, append_use_refusal_detail,
};

/// `payload` with the refusal detail the session selected capability 66 for.
fn detailed(session: &ServeState, mut payload: Vec<u8>, detail: Option<RefusalDetail>) -> Vec<u8> {
    append_refusal_detail(
        &mut payload,
        &session.selected_capabilities.to_vec(),
        detail,
    );
    payload
}

fn step_result(
    session: &ServeState,
    disposition: StepDisposition,
    wait_ms: u32,
) -> (CommandStatus, Vec<u8>) {
    (
        if matches!(
            disposition,
            StepDisposition::Rejected | StepDisposition::TooEarly
        ) {
            CommandStatus::Rejected
        } else {
            CommandStatus::Accepted
        },
        detailed(
            session,
            encode_step_outcome(
                &session.selected_capabilities.to_vec(),
                disposition,
                if session.step_wait_receipts {
                    wait_ms
                } else {
                    0
                },
            ),
            RefusalDetail::of_step(disposition),
        ),
    )
}

/// Preserve the selected command's refusal format when its owner was never called.
pub(super) fn unavailable_payload(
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

pub(super) fn encode(
    session: &mut ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    dispatch: &mut Dispatch,
) -> Result<Vec<u8>, ServeEnd> {
    let sequence = next_sequence(session)?;
    session.integrity.observe(dispatch);
    inventory_capacity::reread_after_command(session, command.command_type, dispatch);
    let (status, result_payload) = match dispatch {
        Dispatch::Interrupted(_) | Dispatch::Retry(_) => {
            return Err(ServeEnd::ControlLost("wake_exit_missing"));
        }

        Dispatch::ServerModal(
            crate::gameplay_transport::server_modal::ServerModalOutcome::Reply(payload)
            | crate::gameplay_transport::server_modal::ServerModalOutcome::LoggedOut(payload),
        ) => (CommandStatus::Accepted, payload.clone()),
        Dispatch::ServerModal(
            crate::gameplay_transport::server_modal::ServerModalOutcome::Unavailable
            | crate::gameplay_transport::server_modal::ServerModalOutcome::Receipt(_),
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
        Dispatch::Step(outcome, step_wait_ms) => {
            step_result(session, outcome.disposition, *step_wait_ms)
        }
        Dispatch::Unregistered
            if command.command_type == COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT =>
        {
            (
                CommandStatus::Rejected,
                unavailable_payload(command.command_type, session.selected_capabilities)?,
            )
        }
        // A STEP denied before movement still carries its negotiated wire result.
        Dispatch::Unregistered if command.command_type == COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT => {
            step_result(session, StepDisposition::Rejected, 0)
        }
        Dispatch::Use(outcome)
            if command.command_type
                == oteryn_protocol_oteryn::item_rotate::COMMAND_TYPE_ITEM_ROTATE =>
        {
            let disposition = outcome.disposition;
            (
                if disposition == UseDisposition::Rejected {
                    CommandStatus::Rejected
                } else {
                    CommandStatus::Accepted
                },
                encode_use_result(disposition).unwrap_or_default(),
            )
        }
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
            let mut payload = payload.unwrap_or_else(|_| {
                encode_use_result(UseDisposition::Rejected).unwrap_or_default()
            });
            append_use_refusal_detail(
                &mut payload,
                &session.selected_capabilities.to_vec(),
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
            if session
                .selected_capabilities
                .contains(oteryn_protocol_oteryn::presentation::CAPABILITY_PRESENTATION_V1)
            {
                oteryn_protocol_oteryn::actor_spell::encode_spell_cast_result_with_detail(
                    outcome.disposition,
                    outcome.refusal_detail,
                )
                .map_err(|_| ServeEnd::Disconnected)?
            } else {
                encode_spell_cast_result(outcome.disposition)
            },
        ),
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
                detailed(
                    session,
                    encode_use_result(disposition).unwrap_or_default(),
                    RefusalDetail::of_use(disposition),
                ),
            )
        }
        Dispatch::CarriedBatch(reply) => (
            CommandStatus::Accepted,
            reply.encode().ok_or(ServeEnd::Disconnected)?.to_vec(),
        ),
        Dispatch::ContainerSort(_) => (CommandStatus::Accepted, vec![1]),
        Dispatch::ContainerPage(page, _) => (CommandStatus::Accepted, page.encode().to_vec()),
        Dispatch::ContainerView(outcome, _) => (
            CommandStatus::Accepted,
            encode_container_view_result(*outcome),
        ),
        Dispatch::Stash(reply) => crate::gameplay_transport::stash::encode_command_reply(reply)
            .map_err(|_| ServeEnd::Disconnected)?,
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
        Dispatch::Look(result, selection, _) => {
            let Ok(payload) = encode_item_look_result_for(&result.result, *selection) else {
                return Err(ServeEnd::Disconnected);
            };
            (CommandStatus::Accepted, payload)
        }
        Dispatch::Reply(status, payload)
            if command.command_type == oteryn_protocol_oteryn::market::COMMAND_TYPE_MARKET
                || command.command_type
                    == oteryn_protocol_oteryn::depot_search::COMMAND_TYPE_DEPOT_SEARCH
                // Post-result backpack publication reads which Quick Loot items moved.
                || (*status == CommandStatus::Accepted
                    && matches!(
                        command.command_type,
                        oteryn_protocol_oteryn::quick_loot::COMMAND_TYPE_QUICK_LOOT
                            | oteryn_protocol_oteryn::quick_loot::COMMAND_TYPE_QUICK_LOOT_V2
                    ))
                // Post-result inventory publication also reads the successful text-write byte.
                || (command.command_type
                    == u32::from(oteryn_protocol_oteryn::mail::COMMAND_TYPE_MAIL)
                    && payload.as_slice()
                        == [oteryn_protocol_oteryn::mail::MailOutcome::TextWritten as u8])
                // Post-result backpack publication reads whether an imbuement was placed or cleared.
                || (*status == CommandStatus::Accepted
                    && forge::imbuement_committed(command, payload))
                || routing::store::is_committed_claim(command.command_type, *status, payload)
                || routing::store::committed_character_service(command, *status, payload)
                    .is_some()
                || (*status == CommandStatus::Accepted
                    && routing::arena_match::is_committed_entry(command, payload)) =>
        {
            (*status, payload.clone())
        }
        Dispatch::Reply(status, payload) => (*status, std::mem::take(payload)),
        Dispatch::TaskBoardDelivery(payload) => (CommandStatus::Accepted, std::mem::take(payload)),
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
        Dispatch::CharacterInfo(
            crate::gameplay_transport::character_info::CharacterInfoReply::TitleIneligible(title),
        ) => (
            CommandStatus::Rejected,
            if session.selected_capabilities.contains(
                oteryn_protocol_oteryn::character_info::CAPABILITY_TITLE_SELECTION_REFUSAL_V1,
            ) {
                oteryn_protocol_oteryn::character_info::encode_ineligible_title(*title).to_vec()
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
        Dispatch::Highscores(HighscoresReply::Refused(detail)) => {
            let mut payload = Vec::new();
            append_command_refusal_detail(
                &mut payload,
                &session.selected_capabilities.to_vec(),
                *detail,
            );
            (CommandStatus::Rejected, payload)
        }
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
        encode_command_error_result(session.generation, sequence, command.command_id, *error)
    } else {
        encode_command_result(
            session.generation,
            sequence,
            command.command_id,
            status,
            payload,
        )
    };
    let result = result.map_err(|error| {
        command::disconnected("result.encode.command_result", format_args!("{error:?}"))
    })?;
    Ok(result)
}

pub(super) fn next_sequence(session: &ServeState) -> Result<u64, ServeEnd> {
    session
        .sequence
        .checked_add(1)
        .ok_or_else(|| super::command::disconnected("command.execute.result_sequence", "none"))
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

#[test]
fn deferred_core_cast_has_decodable_refusal() {
    use oteryn_protocol_oteryn::actor_spell::decode_spell_cast_result;
    let payload = unavailable_payload(
        COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
        SelectedCapabilities::NONE,
    );
    assert!(
        matches!(payload, Ok(bytes) if decode_spell_cast_result(&bytes) == Ok(SpellCastDisposition::Rejected))
    );
}
