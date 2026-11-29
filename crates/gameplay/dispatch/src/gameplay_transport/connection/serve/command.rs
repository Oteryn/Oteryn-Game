//! Decode, reserve and execute one command before producing its ordered output.

use super::*;
use crate::gameplay_transport::hotkey_equip::RejectionStage;
use oteryn_protocol_oteryn as wire;
use oteryn_protocol_oteryn::chat::{COMMAND_TYPE_CHAT_INTENT, ChatDisposition};
use oteryn_protocol_oteryn::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP;

pub(super) struct CommandOutcome {
    pub(super) second_logout: bool,
    pub(super) lost_while_logging_out: bool,
    pub(super) npc_relocation: Option<WorldSpatialObservation>,
    pub(super) training_logged_out: bool,
}

pub(super) async fn execute<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    input: inbound::Input,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let inbound::Input {
        frame,
        arrived_while_buffered,
        buffered_original,
        received_at,
    } = input;
    // Also fence direct/previously buffered dispatch; this is before integrity,
    // command reservation, replay acknowledgement or any owner invocation.
    match command_session_matches(&frame, session.admitted, session.require_session_binding) {
        Ok(false) => return Ok(()),
        Ok(true) => {}
        Err(error) => return Err(close(stream, session.admitted, error).await),
    }
    let command = match decode_wire_envelope(&frame) {
        Err(error) => return Err(close(stream, session.admitted, error).await),
        Ok(envelope) if envelope.connection_generation() != session.generation => {
            return Err(close(
                stream,
                session.admitted,
                FoundationProtocolError::StaleConnectionGeneration,
            )
            .await);
        }
        Ok(envelope) if envelope.message_type() == MessageType::LivenessAck => {
            match envelope
                .liveness_ack(session.generation)
                .and_then(|ack| session.liveness.ack(ack.probe_id))
            {
                Ok(()) => return Ok(()),
                Err(error) => return Err(close(stream, session.admitted, error).await),
            }
        }
        Ok(envelope) if envelope.message_type() != MessageType::ClientCommand => {
            return Err(close(
                stream,
                session.admitted,
                FoundationProtocolError::UnknownMessageType,
            )
            .await);
        }
        Ok(envelope) => match envelope.client_command(session.generation) {
            Ok(command) => command,
            Err(error) => return Err(close(stream, session.admitted, error).await),
        },
    };
    // Charge network commands, including replays, but never the server's delayed step.
    // A full window backpressures reads for at most one second. The bounded held-frame
    // queue and frame reader remain the only buffering; no work reaches the owner yet.
    let limited = if buffered_original {
        false
    } else {
        session.integrity.admit().await
    };
    match session.commands.begin(
        command.command_id,
        session.generation,
        session.sequence,
        buffered_original,
    ) {
        Err((error, expected)) => {
            let _ = match encode_command_protocol_error(
                error,
                session.generation,
                command.command_id,
                expected,
            ) {
                Ok(frame) => write_frame(stream, &frame).await,
                Err(_) => Ok(()),
            };
            return Err(ServeEnd::Closed(error));
        }
        Ok(crate::gameplay_transport::session_ingress::CommandAction::Replay(frame)) => {
            session.sequence += 1; // begin checked the successor before encoding the replay.
            session.admitted.continuity.server_sequence = session.sequence;
            if write_frame(stream, &frame).await.is_err() {
                return Err(ServeEnd::Disconnected);
            }
            return Ok(());
        }
        Ok(crate::gameplay_transport::session_ingress::CommandAction::Pending) => return Ok(()),
        Ok(crate::gameplay_transport::session_ingress::CommandAction::Execute) => {}
    }
    session.admitted.continuity.next_command_id = session.commands.next_command_id();
    let selected_hotkey = command.command_type == COMMAND_TYPE_HOTKEY_EQUIP
        && session
            .selected_capabilities
            .command_selected(command.command_type);
    // A retained unknown Bank operation must reconcile its original outcome. Rejecting it
    // here could hide committed money work. A replay above always keeps its retained result.
    if limited && !session.reconcile_original_bank {
        if selected_hotkey {
            RejectionStage::Throttled.log(command.command_id);
        }
        let mut dispatch = integrity::refusal(session, command.command_type);
        session.sequence = session
            .sequence
            .checked_add(1)
            .ok_or(ServeEnd::Disconnected)?;
        session.admitted.continuity.server_sequence = session.sequence;
        let result = result::encode(session, command, &mut dispatch)?;
        return outbound::finish(
            stream,
            authority,
            session,
            command,
            dispatch,
            (Vec::new(), result),
            CommandOutcome {
                second_logout: false,
                lost_while_logging_out: false,
                npc_relocation: None,
                training_logged_out: false,
            },
        )
        .await;
    }
    // Read/coalesce only before the input permit and before any equipment writer starts.
    let replaced = super::hotkey_equip::replaced(
        stream,
        authority,
        session,
        command,
        tokio::time::Instant::now().saturating_duration_since(received_at),
    )
    .await?;
    let mut input_permit = enter_command_input(authority, session.admitted, command).await?;
    let guard_deferred =
        input_permit.is_some() && !guards(authority, &mut session.admitted, command).await?;
    if guard_deferred && !session.reconcile_original_bank {
        drop(input_permit.take());
    }

    // Count a newly received action once, never its retained replay or delayed step.
    let activity_at = authority.gameplay_idle_now();
    let gameplay_activity = !buffered_original
        && super::super::gameplay_idle::meaningful(
            command,
            session.selected_capabilities.as_slice(),
        );
    // Unknown command types and malformed payloads have no effect. The result payload
    // belongs to the command type, so an unregistered type gets none. USE_INTENT (command
    // type 2, USE-WIRE-V1 #162 5868482467) is dispatched under the same FND-02 CommandId
    // session ingress above for every command. A reserved CommandId never becomes a
    // second operation, including across a same-GameSession connection replacement.
    // Spell retries likewise never cast or pay a second time (SPELL-D3).
    // ACCOUNT_ACHIEVEMENTS_QUERY (command type 10, display contract D223-D228) is a read of
    // the session's own account: the admitted controller's, never the payload's; a session
    // without a controller binding has none and is REJECTED.

    // LOGOUT-RL-01: a second logout read before the first one's result.
    let second_logout = false;
    // A read that failed while a logout ran: the peer is gone once the result is written.
    let lost_while_logging_out = false;
    // CAP-NEG-1: a command type owned by a capability the session did not select is refused
    // like an unregistered one, before any decode or authority call.
    // OPS-SAVE-2: the permit is held while the command runs, not while its result is
    // written, so the shutdown snapshot waits for the effect only.
    if input_permit.is_some()
        && !guard_deferred
        && command.command_type
            == oteryn_protocol_oteryn::house_transfer::COMMAND_TYPE_HOUSE_TRANSFER
        && session
            .selected_capabilities
            .command_selected(command.command_type)
    {
        return super::house_transfer::execute(stream, authority, session, command, input_permit)
            .await;
    }
    if input_permit.is_none() && session.reconcile_original_bank {
        // No current input grant: do not run money work, and do not falsely terminate an
        // accepted original command whose retained Bank status has not been classified.
        return Err(ServeEnd::Disconnected);
    }
    let retained_bank = if input_permit.is_some() && session.reconcile_original_bank {
        let outcome = authority
            .resume_npc_bank(
                session.actor,
                UseCommand {
                    game_session_id: session.admitted.game_session_id,
                    command_id: command.command_id,
                    item_fence: session.admitted.item_fence,
                },
            )
            .await;
        if outcome.as_ref().is_some_and(|outcome| outcome.unknown) {
            return Err(ServeEnd::Disconnected);
        }
        session.reconcile_original_bank = false;
        outcome
    } else {
        None
    };
    // A resumed original Bank operation must retain its historical outcome even
    // when this replacement input is deferred. Only a proven new command gets
    // the ordinary unavailable-input refusal below.
    if guard_deferred && retained_bank.is_none() {
        drop(input_permit.take());
    }
    let npc_relocation = None;
    use oteryn_protocol_oteryn::loop_training::{
        COMMAND_TYPE_OFFLINE_TRAINING_CHOOSE, decode_offline_training_skill,
    };
    let training_action = command.command_type != COMMAND_TYPE_OFFLINE_TRAINING_CHOOSE
        || (session
            .selected_capabilities
            .command_selected(command.command_type)
            && decode_offline_training_skill(command.payload).is_ok());
    if input_permit.is_some()
        && !guard_deferred
        && training_action
        && !authority
            .training_activity(session.admitted, command.command_type)
            .await
    {
        return Err(ServeEnd::Disconnected);
    }
    let mut outcome = CommandOutcome {
        second_logout,
        lost_while_logging_out,
        npc_relocation,
        training_logged_out: false,
    };
    let mut before_use =
        if command.command_type == oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT {
            authority.observe(session.actor).await
        } else {
            None
        };
    if !matches!(
        command.command_type,
        oteryn_protocol_oteryn::stash::COMMAND_TYPE_STASH_INTENT
            | oteryn_protocol_oteryn::stash::COMMAND_TYPE_STASH_ROW_ACTION
    ) {
        session.stash_rows = None;
    }
    let walk_target = autowalk::target(session, command);
    if input_permit.is_some()
        && session
            .selected_capabilities
            .command_selected(command.command_type)
        && ((command.command_type == COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
            && decode_step_intent_selected(
                session.selected_capabilities.as_slice(),
                command.payload,
            )
            .is_ok())
            || (command.command_type == 11 && decode_attack_target_intent(command.payload).is_ok())
            || (command.command_type == 23 && decode_logout_intent(command.payload).is_ok())
            || walk_target.is_some())
    {
        session.target_walk = None;
    }
    let mut dispatch = if let Some(outcome) = retained_bank {
        Dispatch::Npc(
            outcome.disposition,
            NpcUpdate {
                conversation: outcome.conversation,
                window: outcome.window,
            },
            outcome.inventory_changed,
        )
    } else if input_permit.is_none()
        || !session
            .admitted
            .continuity
            .selected_capabilities
            .command_selected(command.command_type)
    {
        if selected_hotkey {
            RejectionStage::InputUnavailable.log(command.command_id);
        }
        Dispatch::Unregistered
    } else if replaced {
        RejectionStage::Superseded.log(command.command_id);
        Dispatch::ItemMove(
            oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Rejected,
            Vec::new(),
            None,
        )
    } else if command.command_type == COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT {
        match route::step(authority, session, command, arrived_while_buffered).await {
            route::StepAction::Wait(due) => {
                session
                    .commands
                    .buffer_step(command)
                    .ok_or(ServeEnd::Disconnected)?;
                // Pacing throttled this input; the buffered original is charged only once.
                session
                    .integrity
                    .observe(&Dispatch::Step(StepOutcome::too_early(), 0));
                if gameplay_activity {
                    session
                        .admitted
                        .continuity
                        .gameplay_idle
                        .activity(activity_at);
                }
                session.buffered = Some(BufferedStep { frame, due });
                authority.observe_gameplay_idle(session.admitted);
                return Ok(());
            }
            route::StepAction::Dispatch(dispatch) => dispatch,
        }
    } else {
        route::execute(stream, authority, session, command, &mut outcome).await?
    };
    if let Dispatch::Training(result) = &dispatch
        && matches!(result.disposition, 1 | 2)
    {
        session
            .admitted
            .continuity
            .gameplay_idle
            .training(activity_at, result.disposition == 1);
    }
    if gameplay_activity && input_permit.is_some() && !matches!(dispatch, Dispatch::Unregistered) {
        session
            .admitted
            .continuity
            .gameplay_idle
            .activity(activity_at);
    }
    authority.observe_gameplay_idle(session.admitted);
    let mut no_path = false;
    if autowalk::too_far(&dispatch)
        && let Some(target) = walk_target
    {
        // Pacing waits must not hold shutdown's player-input permit. The walk takes one
        // permit per actual step, and the original action reacquires one before its retry.
        drop(input_permit.take());
        let walked = Box::pin(autowalk::walk(stream, authority, session, command, target)).await?;
        input_permit = authority
            .enter_input(session.admitted.game_session_id)
            .await;
        match walked {
            autowalk::WalkOutcome::Arrived if input_permit.is_some() => {
                // The walk already published its steps. Only relocation by the retried USE
                // needs another spatial update after its result.
                if before_use.is_some() {
                    before_use = authority.observe(session.actor).await;
                }
                // Exactly one retry of the original CommandId and bytes. Source identity,
                // custody, reach, capacity and fences are read by the existing route.
                dispatch = Box::pin(route::execute(
                    stream,
                    authority,
                    session,
                    command,
                    &mut outcome,
                ))
                .await?;
            }
            autowalk::WalkOutcome::Arrived | autowalk::WalkOutcome::Cancelled => {}
            autowalk::WalkOutcome::NoPath => no_path = true,
        }
    }
    if before_use.is_some()
        && matches!(&dispatch, Dispatch::Use(outcome) if outcome.disposition == UseDisposition::Committed)
    {
        outcome.npc_relocation = newhaven_travel_transport::retire_buffer(
            authority,
            session.actor,
            before_use,
            &mut session.buffered,
        )
        .await;
    }
    // The STEP itself is already committed even if its follow-up callback is uncertain.
    // USE has no terminal effect result until the callback receipt is reconciled.
    if command.command_type == oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT
        && authority
            .quest_callback_unresolved(session.admitted.game_session_id)
            .await
    {
        return Err(ServeEnd::Disconnected);
    }
    dispatch = bank_inventory(authority, session, dispatch).await?;
    drop(input_permit);
    if matches!(dispatch, Dispatch::Appearance(None) | Dispatch::House(None)) {
        return Err(ServeEnd::Disconnected);
    }
    if matches!(dispatch, Dispatch::Vip(None)) {
        return Err(ServeEnd::Disconnected);
    }
    let cast_revision = match &dispatch {
        Dispatch::Spell(cast) | Dispatch::ParameterSpell(cast, _) => {
            cast.vitals.map(|(revision, _)| revision)
        }
        _ => None,
    };
    let cooldown_frames = cooldowns::frames(
        authority,
        session.cooldowns.as_ref(),
        &mut session.admitted.continuity,
        cast_revision,
    )?;
    session.sequence = session.admitted.continuity.server_sequence;
    let Some(result_sequence) = session.sequence.checked_add(1) else {
        return Err(ServeEnd::Disconnected);
    };
    session.sequence = result_sequence;
    session.admitted.continuity.server_sequence = session.sequence;
    outcome.training_logged_out =
        matches!(&dispatch, Dispatch::Training(result) if result.disposition == 3);
    // Encode a typed refusal without running STEP or CHAT post-dispatch effects.
    let result = if guard_deferred
        && matches!(dispatch, Dispatch::Unregistered)
        && session
            .selected_capabilities
            .command_selected(command.command_type)
    {
        let mut refusal = match command.command_type {
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT => Dispatch::Step(StepOutcome::rejected(), 0),
            COMMAND_TYPE_CHAT_INTENT => Dispatch::Chat(
                ChatIntentResult {
                    disposition: ChatDisposition::Rejected,
                    wait_seconds: 0,
                },
                None,
            ),
            oteryn_protocol_oteryn::pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT => {
                Dispatch::Attack(oteryn_protocol_oteryn::attack::AttackIntentDisposition::Rejected)
            }
            COMMAND_TYPE_HOTKEY_EQUIP => {
                Dispatch::ItemMove(ItemMoveOutcome::Rejected, Vec::new(), None)
            }
            _ if is_read_request(command, session.selected_capabilities.as_slice()) => {
                Dispatch::Reply(
                    crate::foundation::CommandStatus::Rejected,
                    wire::COMMAND_BUSY_REFUSAL.to_vec(),
                )
            }
            _ => Dispatch::Unregistered,
        };
        result::encode(session, command, &mut refusal)?
    } else {
        result::encode(session, command, &mut dispatch)?
    };
    outbound::finish(
        stream,
        authority,
        session,
        command,
        dispatch,
        (cooldown_frames, result),
        outcome,
    )
    .await?;
    if no_path {
        use oteryn_protocol_oteryn::tutorial_notices::TutorialNotice;
        tutorial_notices_transport::emit_notice(
            stream,
            &mut session.admitted,
            &mut session.sequence,
            &TutorialNotice::StatusText("There is no way.".into()),
        )
        .await
        .ok_or(ServeEnd::Disconnected)?;
    }
    Ok(())
}

// Classify the request without invoking its owner. Mutating variants of a
// shared command type keep their existing refusal.
fn is_read_request(command: wire::ClientCommandView<'_>, selected: &[u32]) -> bool {
    let payload = command.payload;
    match command.command_type {
        wire::account_achievements::COMMAND_TYPE_ACCOUNT_ACHIEVEMENTS_QUERY
        | wire::highscores::COMMAND_TYPE_HIGHSCORES_QUERY_V1
        | wire::quest_log::COMMAND_TYPE_QUEST_LOG_QUERY
        | wire::capability_tables::COMMAND_TYPE_ITEM_LOOK_INTENT
        | wire::guild::COMMAND_TYPE_GUILD_QUERY
        | wire::party::COMMAND_TYPE_PARTY_QUERY
        | wire::vip::COMMAND_TYPE_VIP_QUERY
        | wire::house::COMMAND_TYPE_HOUSE_QUERY
        | wire::world_event::COMMAND_TYPE_WORLD_EVENT_QUERY
        | wire::guild_bank::COMMAND_TYPE_GUILD_BANK_QUERY
        | wire::cyclopedia::COMMAND_TYPE_CYCLOPEDIA_QUERY
        | wire::house_move_out::COMMAND_TYPE_HOUSE_MOVE_OUT_QUERY
        | wire::cyclopedia::COMMAND_TYPE_SUBAREA_QUERY
        | wire::character_info::COMMAND_TYPE_CHARACTER_INFO
        | wire::boss_encounter::COMMAND_TYPE_BOSS_COOLDOWNS
        | wire::party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY
        | wire::raid_schedule::COMMAND_TYPE_RAID_SCHEDULE_QUERY
        | wire::house_podium::COMMAND_QUERY
        | wire::house_podium::COMMAND_PROJECTION
        | wire::daily_boost::COMMAND_TYPE_DAILY_BOOST_QUERY
        | wire::depot_search::COMMAND_TYPE_DEPOT_SEARCH
        | wire::store::COMMAND_TYPE_STORE_CATALOGUE_PAGE
        | wire::store::COMMAND_TYPE_STORE_HISTORY_PAGE
        | wire::animus_mastery::COMMAND_TYPE_ANIMUS_MASTERY_QUERY
        | wire::arena::COMMAND_TYPE_ARENA_CATALOGUE
        | wire::atelier::COMMAND_TYPE_ATELIER_QUERY
        | wire::boss_encounter::COMMAND_TYPE_BOSS_REWARD_OPEN
        | wire::daily_reward::COMMAND_TYPE_DAILY_REWARD_QUERY
        | wire::cyclopedia_character::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB
        | wire::boss_rewards::COMMAND_TYPE_BOSS_REWARD_BROWSE
        | wire::browse_field::COMMAND_TYPE_BROWSE_FIELD_INTENT
        | wire::team_finder_members::COMMAND_TYPE_TEAM_FINDER_QUERY
        | wire::atelier::resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY
        | wire::loyalty_skills::COMMAND_TYPE_LOYALTY_SKILLS_QUERY
        | wire::condition_status::COMMAND_TYPE_CONDITION_STATUS_QUERY
        | wire::rest_status::COMMAND_TYPE_REST_STATUS_QUERY
        | wire::battle_instinct_status::COMMAND_TYPE_BATTLE_INSTINCT_STATUS_QUERY
        | wire::skill_progress::COMMAND_TYPE_SKILL_PROGRESS_QUERY
        | wire::party_effects::COMMAND_TYPE_PARTY_EFFECTS_QUERY
        | wire::store::COMMAND_TYPE_STORE_PURCHASE_HISTORY_PAGE
        | wire::skill_display::COMMAND_TYPE_SKILL_DISPLAY_QUERY
        | wire::weapon_proficiency::COMMAND_TYPE_PROFICIENCY_BROWSE
        | wire::weapon_proficiency::COMMAND_TYPE_PROFICIENCY_CATALOGUE
        | wire::potion_durations::COMMAND_TYPE_POTION_DURATIONS_QUERY
        | wire::death_protection::COMMAND_TYPE_DEATH_PROTECTION_QUERY
        | wire::item_forge::COMMAND_TYPE_FORGE_DUST_QUERY
        | wire::mechanics_status::COMMAND_TYPE_MECHANICS_STATUS_QUERY
        | wire::imbuement_details::COMMAND_TYPE_IMBUEMENT_DETAILS
        | wire::weapon_proficiency_state::COMMAND_TYPE_WEAPON_PROFICIENCY_STATE
        | wire::spellbook_details::COMMAND_TYPE_SPELLBOOK_QUERY
        | wire::analyser_catalogue::COMMAND_TYPE_ANALYSER_ITEM_QUERY
        | wire::analyser_party::COMMAND_TYPE_ANALYSER_PARTY_QUERY
        | wire::server_modal::COMMAND_TYPE_SERVER_MODAL_QUERY
        | wire::daily_reward::details::COMMAND_TYPE
        | wire::house_podium::preview::COMMAND_PREVIEW
        | wire::battle_metadata::COMMAND_TYPE_BATTLE_METADATA_QUERY
        | wire::personal_map_marks::COMMAND_TYPE_PERSONAL_MAP_MARKS_QUERY
        | wire::forge_preview::COMMAND_TYPE_FORGE_PREVIEW
        | wire::chat::console::COMMAND
        | wire::store::browse::COMMAND_TYPE
        | wire::wheel_presentation::COMMAND_TYPE_WHEEL_PRESENTATION
        | wire::gem_presentation::COMMAND_TYPE_GEM_PRESENTATION
        | wire::daily_reward::returner::QUERY
        | wire::market_details::COMMAND_TYPE_MARKET_DETAILS
        | wire::action_bar_cooldowns::COMMAND_TYPE_ACTION_BAR_COOLDOWNS_QUERY
        | wire::task_board::full::COMMAND_WEEKLY_RESULTS
        | wire::cyclopedia::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY
        | wire::store::cosmetic_tokens::BALANCE
        | wire::atelier::v2::COMMAND_TYPE_ATELIER_V2_QUERY
        | wire::sanction_record::COMMAND_TYPE_SANCTION_RECORD_QUERY
        | wire::server_info::COMMAND_TYPE_SERVER_INFO_QUERY
        | wire::highscores_catalogue::COMMAND_CATALOGUE
        | wire::highscores_catalogue::COMMAND_QUERY
        | wire::item_inscription::COMMAND_TYPE_ITEM_INSCRIPTION_READ
        | wire::channel_switch::COMMAND_TYPE_CHANNEL_SWITCH_STATUS
        | wire::channel_switch::COMMAND_TYPE_CHANNEL_LOAD
        | wire::daily_reward::COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY
        | wire::daily_reward::details::COMMAND_TYPE_WITH_RESET
        | wire::appearance::familiar::QUERY
        | wire::imbuement_details::COMMAND_TYPE_IMBUEMENT_PROTECTION
        | wire::imbuement_details::COMMAND_TYPE_IMBUEMENT_AFFORDABILITY
        | wire::highscores_catalogue::COMMAND_BATTLEYE_CATALOGUE
        | wire::cyclopedia_character::blessings_dialog::COMMAND_TYPE_BLESSINGS_HOLDINGS
        | wire::death_protection::COMMAND_TYPE_DEATH_REPORT_QUERY
        | wire::store::browse::COMMAND_TYPE_RECENT
        | wire::store::browse::COMMAND_TYPE_BANNERS
        | wire::death_protection::COMMAND_TYPE_DEATH_OCCURRENCE
        | wire::cyclopedia_character::kill_credits::COMMAND_TYPE_PLAYER_KILL_CREDITS
        | wire::item_inscription::COMMAND_TYPE_ITEM_INSCRIPTION_ATTRIBUTION
        | wire::analyser_party::COMMAND_TYPE_ANALYSER_PARTY_INTERVAL
        | wire::analyser_catalogue::COMMAND_TYPE_ANALYSER_NPC_PRICES
        | wire::zones_nologout::COMMAND_TYPE_PLAYER_STATUS_QUERY
        | wire::loop_training::COMMAND_TYPE_OFFLINE_TRAINING_SKILLS
        | wire::target_move::COMMAND_TYPE_FOLLOW_STATE
        | wire::actor_spell::COMMAND_TYPE_MANA_SHIELD_REMAINING
        | wire::container_tree::COMMAND_TYPE_CONTAINER_VIEW_SEEK
        | wire::wheel_presentation::COMMAND_TYPE_WHEEL_INSPECT_CHARACTER
        | wire::wheel_presentation::COMMAND_TYPE_WHEEL_GIFT_OF_LIFE_STATUS
        | wire::account_achievements::COMMAND_TYPE_ACCOUNT_ACHIEVEMENTS_FILTER
        | wire::animus_mastery::COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY
        | wire::charm_progression::catalogue::COMMAND_TYPE_BESTIARY_ANIMUS_XP_QUERY
        | wire::house::COMMAND_TYPE_HOUSE_AUCTION_LIST => true,
        wire::container_tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT => matches!(
            wire::container_tree::decode_container_view_intent(payload),
            Ok(wire::container_tree::ContainerViewIntent::Open { .. }
                | wire::container_tree::ContainerViewIntent::Up { .. })
        ),
        wire::depot::COMMAND_TYPE_DEPOT_INTENT => wire::depot::decode_depot_intent_at(
            payload,
            selected.contains(&wire::item_view::CAPABILITY_CONTAINER_MANUAL_SORT_V1),
        )
        .is_ok_and(|(intent, _)| intent.action == wire::depot::DepotAction::Browse),
        wire::timed_item::COMMAND_TYPE_TIMED_ITEM_INTENT => {
            wire::timed_item::decode_timed_item_intent(payload)
                .is_ok_and(|intent| intent.action == wire::timed_item::TimedAction::Inspect)
        }
        wire::vip::COMMAND_TYPE_VIP_CONSENT => {
            wire::vip::decode_request(command.command_type, payload)
                .is_ok_and(|request| request.operation == wire::vip::Operation::Status)
        }
        wire::loop_training::COMMAND_TYPE_EXERCISE_TRAINING => matches!(
            wire::loop_training::decode_exercise_training(payload),
            Ok(wire::loop_training::ExerciseIntent::Status)
        ),
        wire::stash::COMMAND_TYPE_STASH_INTENT => wire::stash::decode_stash_query(payload)
            .is_ok_and(|(intent, _)| intent.action == wire::stash::StashAction::Browse),
        wire::market::COMMAND_TYPE_MARKET => wire::market::decode_request(payload)
            .is_ok_and(|request| matches!(request.action, 1..=4)),
        wire::charm_progression::COMMAND_TYPE_CHARM_PROGRESSION => matches!(
            wire::charm_progression::decode_charm_progression_request(payload),
            Ok(wire::charm_progression::CharmProgressionAction::Query)
        ),
        wire::imbuement::COMMAND_TYPE_IMBUEMENT => {
            wire::imbuement::decode_imbuement_request(payload)
                .is_ok_and(|request| request.action == wire::imbuement::ImbuementAction::Query)
        }
        wire::task_board::COMMAND_TYPE_TASK_BOARD => {
            wire::task_board::decode_task_board_request(payload)
                .is_ok_and(|request| request.action == 0)
        }
        wire::npc_shop::COMMAND_TYPE_NPC_SHOP => wire::npc_shop::decode_npc_shop_intent_for(
            payload,
            selected.contains(&wire::npc_shop::CAPABILITY_NPC_SHOP_OPTIONS_V1),
        )
        .is_ok_and(|(intent, _)| intent.action == wire::npc_shop::NpcShopAction::Look),
        wire::inspection::COMMAND_TYPE_INSPECTION => wire::inspection::decode_request(payload)
            .is_ok_and(|request| {
                !matches!(
                    request,
                    wire::inspection::Request::Permission { action: 1..=5, .. }
                )
            }),
        wire::prey::COMMAND_TYPE_PREY => matches!(
            wire::prey::decode_request(payload),
            Ok(wire::prey::Request::Query)
        ),
        wire::hazard::COMMAND_TYPE_HAZARD
        | wire::cyclopedia_tracker::COMMAND_TYPE_BESTIARY_TRACKER
        | wire::cyclopedia_tracker::COMMAND_TYPE_BOSSTIARY_TRACKER => payload.is_empty(),
        wire::exiva::COMMAND_TYPE_EXIVA_SETTINGS => wire::exiva::Request::decode(payload)
            .is_some_and(|request| request.operation == wire::exiva::Operation::List),
        wire::item_forge::COMMAND_TYPE_ITEM_FORGE => wire::item_forge::Request::decode(payload)
            .is_some_and(|request| request.operation == wire::item_forge::Operation::QueryHistory),
        wire::hireling::COMMAND_TYPE_HIRELING => matches!(
            wire::hireling::Request::decode(payload),
            Some(wire::hireling::Request::Query)
        ),
        wire::cyclopedia_character::COMMAND_TYPE_CYCLOPEDIA_BADGES => {
            use wire::cyclopedia_character::badge_visibility::Request;
            payload.is_empty() || matches!(Request::decode(payload), Ok(Request::Query(_)))
        }
        wire::arena::COMMAND_TYPE_ARENA_MATCH => matches!(
            wire::arena::decode_match_request(payload),
            Ok(wire::arena::ArenaAction::Status
                | wire::arena::ArenaAction::Drome(wire::arena::DromeAction::Status))
        ),
        wire::hireling::management::COMMAND_TYPE_HIRELING_MANAGEMENT => matches!(
            wire::hireling::management::Request::decode(payload),
            Some(
                wire::hireling::management::Request::List
                    | wire::hireling::management::Request::Projection
            )
        ),
        wire::bosstiary_slots::COMMAND_TYPE_BOSSTIARY_SLOTS => matches!(payload, [0] | [3, 0]),
        wire::cast::COMMAND_TYPE_CAST_CONTROL => {
            matches!(
                wire::cast::Message::decode(payload),
                Ok(wire::cast::Message::ControlQuery)
            )
        }
        wire::cast::COMMAND_TYPE_CAST_CONSENT => {
            matches!(
                wire::cast::Message::decode(payload),
                Ok(wire::cast::Message::ConsentQuery)
            )
        }
        wire::coin_transfer::COMMAND => {
            wire::coin_transfer::decode(payload).is_ok_and(|request| request.action == 3)
        }
        wire::coin_market::COMMAND => wire::coin_market::decode(payload)
            .is_ok_and(|request| matches!(request.action, 1 | 2 | 7..=9)),
        wire::house_sale::COMMAND => {
            wire::house_sale::decode_request(payload).is_ok_and(|request| request.action == 0)
        }
        wire::stash::COMMAND_TYPE_STASH_ROW_ACTION => wire::stash::decode_stash_row_intent(payload)
            .is_ok_and(|intent| !intent.action.changes_loot_list()),
        wire::quick_loot::COMMAND_TYPE_QUICK_LOOT_DESTINATIONS => {
            wire::quick_loot::decode_quick_loot_request(payload).is_ok_and(|request| {
                request.action == wire::quick_loot::QuickLootAction::ReviewDestinations
            })
        }
        _ => false,
    }
}

async fn bank_inventory<A>(
    authority: &A,
    session: &mut ServeState,
    dispatch: Dispatch,
) -> Result<Dispatch, ServeEnd>
where
    A: FreshAdmissionAuthority,
{
    Ok(
        // Native deposit/withdraw custody changes use the same inventory refresh as a trade.
        // Typed refusals and balance-only transfers do not manufacture an inventory mutation.
        match dispatch {
            Dispatch::Npc(disposition, update, true) => {
                let mut deltas = Vec::new();
                if let Some(view) = session.item_view.as_mut() {
                    let Some(inventory) = item_move::observe_inventory(
                        authority,
                        session.actor,
                        session.admitted.game_session_id,
                        view,
                    )
                    .await
                    else {
                        return Err(ServeEnd::Disconnected);
                    };
                    let Ok(delta) = view.inventory_committed(inventory) else {
                        return Err(ServeEnd::Disconnected);
                    };
                    session.admitted.continuity.item_view = view.continuity();
                    deltas.extend(delta);
                }
                Dispatch::NpcTrade(disposition, update, deltas)
            }
            other => other,
        },
    )
}

fn selected_logout(
    admitted: AdmittedSession,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> bool {
    command.command_type == COMMAND_TYPE_LOGOUT_INTENT
        && admitted
            .continuity
            .selected_capabilities
            .command_selected(command.command_type)
        && decode_logout_intent(command.payload).is_ok()
}

pub(super) async fn enter_command_input<'a, A: FreshAdmissionAuthority>(
    authority: &'a A,
    admitted: AdmittedSession,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> Result<Option<crate::gameplay_transport::input_gate::InputPermit<'a>>, ServeEnd> {
    if selected_logout(admitted, command) {
        return authority
            .enter_logout_input(admitted.game_session_id)
            .await
            .map(Some)
            .ok_or(ServeEnd::Disconnected);
    }
    Ok(authority.enter_input(admitted.game_session_id).await)
}

/// Keep holder contention distinct from lost authority in both command loops.
pub(super) async fn guards<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &mut AdmittedSession,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> Result<bool, ServeEnd> {
    let admitted_for_guard = *admitted;
    let logout_deadline = selected_logout(*admitted, command)
        .then(|| tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW);
    let house_input = match admitted.continuity.house_input_pending {
        Some(false) => Ok(()),
        pending => {
            let result = retry_command_guard(logout_deadline, || {
                authority.house_transfer_input(admitted_for_guard)
            })
            .await;
            if pending == Some(true) && result.is_ok() {
                admitted.continuity.house_input_pending = Some(false);
            }
            result
        }
    };
    let failure = match house_input {
        Err(error) => Some(("house_transfer_input", error)),
        Ok(()) => {
            let activity_deadline = logout_deadline.or_else(|| {
                (command.command_type == COMMAND_TYPE_HOTKEY_EQUIP
                    && admitted
                        .continuity
                        .selected_capabilities
                        .command_selected(command.command_type))
                .then(|| tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW)
            });
            retry_command_guard(activity_deadline, || {
                authority.activity_transfer_input(*admitted)
            })
            .await
            .err()
            .map(|error| ("activity_transfer_input", error))
        }
    };
    let Some((guard, error)) = failure else {
        return Ok(true);
    };
    let kind = match error {
        crate::durability::DurabilityError::RootUnavailable => "holder_busy",
        crate::durability::DurabilityError::RootPassDeadlineExceeded => "deadline",
        _ => {
            operator_event(&format!(
                "event=command_guard_failed guard={guard} command_type={} command_id={}",
                command.command_type, command.command_id,
            ));
            return Err(ServeEnd::Disconnected);
        }
    };
    operator_event(&format!(
        "event=command_guard_deferred guard={guard} kind={kind} command_type={} command_id={}",
        command.command_type, command.command_id,
    ));
    // A logout still needs these authority checks. On an exhausted recovery
    // window the existing control-loss path owns the session.
    if logout_deadline.is_some() {
        return Err(ServeEnd::Disconnected);
    }
    Ok(false)
}

async fn retry_command_guard<
    F: std::future::Future<Output = Result<(), crate::durability::DurabilityError>>,
>(
    deadline: Option<tokio::time::Instant>,
    mut check: impl FnMut() -> F,
) -> Result<(), crate::durability::DurabilityError> {
    use crate::durability::DurabilityError;

    loop {
        let result = check().await;
        if !matches!(
            result,
            Err(DurabilityError::RootUnavailable | DurabilityError::RootPassDeadlineExceeded)
        ) {
            return result;
        }
        let retry_at = tokio::time::Instant::now() + crate::gameplay_transport::HOLDER_RETRY_FLOOR;
        if deadline.is_none_or(|deadline| retry_at >= deadline) {
            return result;
        }
        tokio::time::sleep_until(retry_at).await;
    }
}
