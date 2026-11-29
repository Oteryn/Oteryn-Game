//! Decode, reserve and execute one command before producing its ordered output.

use super::*;
use crate::gameplay_transport::hotkey_equip::RejectionStage;
use oteryn_protocol_oteryn::chat::{COMMAND_TYPE_CHAT_INTENT, ChatDisposition};
use oteryn_protocol_oteryn::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP;

pub(super) fn disconnect(
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    stage: &'static str,
    kind: impl std::fmt::Debug,
) -> ServeEnd {
    operator_event(&format!(
        "event=command_disconnected command_type={} command_id={} stage={stage} kind={kind:?}",
        command.command_type, command.command_id,
    ));
    ServeEnd::Disconnected
}

pub(super) fn disconnect_at(
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    stage: &'static str,
    kind: &'static str,
    end: ServeEnd,
) -> ServeEnd {
    if matches!(end, ServeEnd::Disconnected) {
        disconnect(command, stage, kind)
    } else {
        end
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static PREFLIGHT_TEST_HOLDER: std::cell::Cell<Option<crate::durability::IssuedSemanticPass>>;
}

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
            if let Err(error) = write_frame(stream, &frame).await {
                return Err(disconnect(command, "ingress_replay_write", error.kind()));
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
            .ok_or_else(|| disconnect(command, "throttle_sequence", "sequence_overflow"))?;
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
    .await
    .map_err(|end| disconnect_at(command, "hotkey_preflight", "input_or_refresh", end))?;
    let mut input_permit = enter_command_input(authority, session.admitted, command).await?;
    #[cfg(test)]
    if let Ok(Some(holder)) = PREFLIGHT_TEST_HOLDER.try_with(std::cell::Cell::take) {
        holder
            .run(|_, _| Box::pin(async { Ok(()) }))
            .await
            .map_err(|error| disconnect(command, "test_preflight_holder", error))?;
    }
    let guard_deferred = input_permit.is_some()
        && guards(authority, &mut session.admitted, command)
            .await?
            .is_some();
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
            .await
            .map_err(|end| disconnect_at(command, "house_transfer", "transfer_unavailable", end));
    }
    if input_permit.is_none() && session.reconcile_original_bank {
        // No current input grant: do not run money work, and do not falsely terminate an
        // accepted original command whose retained Bank status has not been classified.
        log_preflight_use_failure(command, "retained_npc_input_unavailable");
        return Err(disconnect(
            command,
            "retained_npc_input_unavailable",
            "input_permit_unavailable",
        ));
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
            log_preflight_use_failure(command, "retained_npc_unresolved");
            return Err(disconnect(
                command,
                "retained_npc_unresolved",
                "unknown_receipt",
            ));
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
        log_preflight_use_failure(command, "training_activity_unresolved");
        return Err(disconnect(
            command,
            "training_activity_unresolved",
            "training_checkpoint_unavailable",
        ));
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
    } else if guard_deferred
        && command.command_type == oteryn_protocol_oteryn::npc_service::COMMAND_TYPE_NPC_TALK_INTENT
        && session
            .selected_capabilities
            .command_selected(command.command_type)
    {
        Dispatch::Npc(
            NpcIntentDisposition::RateLimited,
            NpcUpdate::default(),
            false,
        )
    } else if input_permit.is_none()
        && command.command_type == oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT
        && session
            .selected_capabilities
            .command_selected(command.command_type)
    {
        if guard_deferred
            && matches!(
                walk_target,
                Some(crate::gameplay_transport::AutoWalkTarget::Item(
                    ItemKey::Entity(_)
                ))
            )
        {
            routing::refuse_unavailable_use(command, "input_guard_deferred")
        } else {
            routing::refuse_use(
                command,
                if guard_deferred {
                    "input_guard_deferred"
                } else {
                    "input_unavailable"
                },
            )
        }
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
                    .ok_or_else(|| disconnect(command, "step_buffer", "reservation_missing"))?;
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
        let walked = Box::pin(autowalk::walk(stream, authority, session, command, target))
            .await
            .map_err(|end| disconnect_at(command, "approach_walk", "walk_interrupted", end))?;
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
        routing::log_unresolved_use(command, "quest_use_callback");
        return Err(disconnect(command, "quest_use_callback", "unknown_receipt"));
    }
    dispatch = bank_inventory(authority, session, command, dispatch).await?;
    drop(input_permit);
    if matches!(dispatch, Dispatch::Appearance(None) | Dispatch::House(None)) {
        return Err(disconnect(
            command,
            "appearance_or_house_result",
            "owner_unavailable",
        ));
    }
    if matches!(dispatch, Dispatch::Vip(None)) {
        return Err(disconnect(command, "vip_result", "owner_unavailable"));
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
        return Err(disconnect(command, "result_sequence", "sequence_overflow"));
    };
    session.sequence = result_sequence;
    session.admitted.continuity.server_sequence = session.sequence;
    outcome.training_logged_out =
        matches!(&dispatch, Dispatch::Training(result) if result.disposition == 3);
    // The refusal is a command receipt only. It must never emit owner effects.
    let result = if guard_deferred && matches!(dispatch, Dispatch::Unregistered) {
        let mut refusal = guard_refusal(session.selected_capabilities, command)?;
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
        .ok_or_else(|| disconnect(command, "approach_notice", "projection_or_write_failed"))?;
    }
    Ok(())
}

pub(super) fn guard_refusal(
    selected: SelectedCapabilities,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> Result<Dispatch, ServeEnd> {
    use oteryn_protocol_oteryn::{
        actor_spell::{
            COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT, SpellCastDisposition,
            encode_spell_cast_result,
        },
        actor_spell_v2::{
            COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2, ParameterSpellCastResult,
            encode_parameter_spell_cast_result,
        },
        appearance::{COMMAND_TYPE_APPEARANCE_CHANGE, ChangeResult},
        attack::{
            AttackIntentDisposition, COMMAND_TYPE_ATTACK_TARGET_INTENT,
            COMMAND_TYPE_FIGHT_MODES_INTENT, encode_attack_intent_result,
        },
        chat::encode_chat_intent_result,
        item_view::{COMMAND_TYPE_ITEM_MOVE_INTENT, ItemMoveOutcome},
        logout::{COMMAND_TYPE_LOGOUT_INTENT, LogoutResult, decode_logout_intent},
        pvp_expert::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
        world_object::COMMAND_TYPE_USE_INTENT,
    };
    let command_type = command.command_type;
    if !selected.command_selected(command_type) {
        return Ok(Dispatch::Unregistered);
    }
    let rejected = crate::foundation::CommandStatus::Rejected;
    Ok(match command_type {
        COMMAND_TYPE_LOGOUT_INTENT => {
            if decode_logout_intent(command.payload).is_ok() {
                Dispatch::Logout(LogoutResult::Busy)
            } else {
                Dispatch::Unregistered
            }
        }
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT => Dispatch::Step(StepOutcome::rejected(), 0),
        COMMAND_TYPE_USE_INTENT => Dispatch::Use(UseOutcome::rejected()),
        COMMAND_TYPE_ITEM_MOVE_INTENT | COMMAND_TYPE_HOTKEY_EQUIP => {
            Dispatch::ItemMove(ItemMoveOutcome::Rejected, Vec::new(), None)
        }
        COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT => Dispatch::Reply(
            rejected,
            encode_spell_cast_result(SpellCastDisposition::Rejected),
        ),
        COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2 => Dispatch::Reply(
            rejected,
            encode_parameter_spell_cast_result(&ParameterSpellCastResult {
                disposition: SpellCastDisposition::Rejected,
                feedback: None,
                editor: None,
            })
            .map_err(|_| ServeEnd::Disconnected)?,
        ),
        COMMAND_TYPE_CHAT_INTENT => Dispatch::Reply(
            rejected,
            encode_chat_intent_result(&ChatIntentResult {
                disposition: ChatDisposition::Rejected,
                wait_seconds: 0,
            })
            .map_err(|_| ServeEnd::Disconnected)?,
        ),
        COMMAND_TYPE_ATTACK_TARGET_INTENT
        | COMMAND_TYPE_FIGHT_MODES_INTENT
        | COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT => Dispatch::Reply(
            rejected,
            encode_attack_intent_result(AttackIntentDisposition::Rejected),
        ),
        oteryn_protocol_oteryn::daily_boost::COMMAND_TYPE_DAILY_BOOST_QUERY
        | oteryn_protocol_oteryn::party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY => Dispatch::Reply(
            rejected,
            oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL.to_vec(),
        ),
        COMMAND_TYPE_APPEARANCE_CHANGE => {
            let (status, payload) =
                appearance_change::result(ChangeResult::Rejected).ok_or(ServeEnd::Disconnected)?;
            Dispatch::Reply(status, payload)
        }
        oteryn_protocol_oteryn::forge_preview::COMMAND_TYPE_FORGE_PREVIEW => {
            let Some(request) =
                oteryn_protocol_oteryn::forge_preview::Request::decode(command.payload)
            else {
                return Ok(Dispatch::Unregistered);
            };
            let payload = crate::gameplay_transport::forge_preview::refused_reply(request.nonce)
                .ok_or(ServeEnd::Disconnected)?;
            Dispatch::Reply(rejected, payload)
        }
        _ => Dispatch::Unregistered,
    })
}

fn log_preflight_use_failure(
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    path: &'static str,
) {
    if command.command_type == oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT {
        routing::log_unresolved_use(command, path);
    }
}

async fn bank_inventory<A>(
    authority: &A,
    session: &mut ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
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
                        return Err(disconnect(
                            command,
                            "npc_inventory_read",
                            "inventory_unavailable",
                        ));
                    };
                    let delta = view
                        .inventory_committed(inventory)
                        .map_err(|error| disconnect(command, "npc_inventory_delta", error))?;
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
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum InputGuard {
    House,
    Activity,
}

impl InputGuard {
    fn name(self) -> &'static str {
        match self {
            Self::House => "house_transfer_input",
            Self::Activity => "activity_transfer_input",
        }
    }
}

pub(super) async fn guards<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &mut AdmittedSession,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> Result<Option<InputGuard>, ServeEnd> {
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
        Err(error) => Some((InputGuard::House, error)),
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
                authority.activity_transfer_input(*admitted, command.command_id)
            })
            .await
            .err()
            .map(|error| (InputGuard::Activity, error))
        }
    };
    let Some((guard, error)) = failure else {
        return Ok(None);
    };
    let kind = match error {
        crate::durability::DurabilityError::RootUnavailable => "holder_busy",
        crate::durability::DurabilityError::RootPassDeadlineExceeded => "deadline",
        _ => {
            operator_event(&format!(
                "event=command_guard_failed guard={} command_type={} command_id={}",
                guard.name(),
                command.command_type,
                command.command_id,
            ));
            return Err(disconnect(command, guard.name(), error));
        }
    };
    operator_event(&format!(
        "event=command_guard_deferred guard={} kind={kind} command_type={} command_id={}",
        guard.name(),
        command.command_type,
        command.command_id,
    ));
    // A logout still needs these authority checks. On an exhausted recovery
    // window the existing control-loss path owns the session.
    if logout_deadline.is_some() {
        return Err(disconnect(command, guard.name(), error));
    }
    Ok(Some(guard))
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
