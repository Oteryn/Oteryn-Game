//! Decode, reserve and execute one command before producing its ordered output.

use super::*;
use crate::foundation::admission_authority_publication::GameSessionUseAuthorizationErrorV1;
use crate::gameplay_transport::{
    forge_world_open::selected as forge_world_open_selected, hotkey_equip::RejectionStage,
};
use oteryn_protocol_oteryn::{
    chat::{COMMAND_TYPE_CHAT_INTENT, ChatDisposition},
    forge_world_open::{COMMAND_TYPE_FORGE_WORLD_OPEN, Request as ForgeWorldOpenRequest},
};

pub(super) struct CommandOutcome {
    pub(super) second_logout: bool,
    pub(super) lost_while_logging_out: bool,
    pub(super) npc_relocation: Option<WorldSpatialObservation>,
    pub(super) training_logged_out: bool,
}

#[cfg(test)]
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
    execute_after_probe(stream, authority, session, input, None).await
}

fn receipt_selected(session: &ServeState, command_type: u32) -> bool {
    crate::durability::command_replay::ReceiptKey::covers(command_type)
        && session.selected_capabilities.command_selected(command_type)
}

pub(super) async fn probe_ready_frame(
    authority: &impl FreshAdmissionAuthority,
    session: &ServeState,
    frame: &[u8],
) -> Option<Option<Dispatch>> {
    if session.reconcile_original_bank
        || !matches!(
            command_session_matches(frame, session.admitted, session.require_session_binding),
            Ok(true)
        )
    {
        return None;
    }
    let command = decode_wire_envelope(frame)
        .ok()?
        .client_command(session.generation)
        .ok()?;
    if command.command_id != session.commands.next_command_id()
        || !receipt_selected(session, command.command_type)
    {
        return None;
    }
    Some(routing::receipt::replay(authority, &session.admitted, command).await)
}

pub(super) async fn execute_after_probe<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    input: inbound::Input,
    replayed: Option<Option<Dispatch>>,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let budget = decode_wire_envelope(&input.frame)
        .ok()
        .and_then(|envelope| envelope.client_command(session.generation).ok())
        .and_then(|command| match command.command_type {
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
            | oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT => {
                Some(crate::durability::ROOT_RECOVERY_WINDOW)
            }
            oteryn_protocol_oteryn::inspection::COMMAND_TYPE_INSPECTION => {
                Some(crate::gameplay_transport::COMMAND_HOLDER_WINDOW)
            }
            _ => None,
        });
    if let Some(budget) = budget {
        let deadline = input.received_at + budget;
        return crate::gameplay_transport::within_operation(
            deadline,
            Box::pin(execute_inner(stream, authority, session, input, replayed)),
        )
        .await
        .map_err(|_| ServeEnd::Disconnected)?;
    }
    Box::pin(execute_inner(stream, authority, session, input, replayed)).await
}

// Construct the generated route off the command poll frame and pass only
// its pointer through the task-local holder retry scope.
#[inline(never)]
fn start_route<'a, S, A>(
    stream: &'a mut S,
    authority: &'a A,
    session: &'a mut ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'a>,
    outcome: &'a mut CommandOutcome,
) -> std::pin::Pin<Box<impl Future<Output = Result<Dispatch, ServeEnd>> + 'a>>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    Box::pin(routing::receipt::after_probe(
        session.admitted.game_session_id,
        command,
        route::execute(stream, authority, session, command, outcome),
    ))
}

async fn reconcile_bank(
    authority: &impl FreshAdmissionAuthority,
    session: &mut ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> Result<Option<NpcTalkOutcome>, ServeEnd> {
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
        operator_event(&format!(
            "event=command_unavailable stage=retained_npc_receipt_unknown command_type={} command_id={}",
            command.command_type, command.command_id,
        ));
        return Err(ServeEnd::Disconnected);
    }
    session.reconcile_original_bank = false;
    Ok(outcome)
}

async fn execute_inner<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    input: inbound::Input,
    replayed: Option<Option<Dispatch>>,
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
            match envelope.liveness_ack(session.generation).and_then(|ack| {
                session
                    .liveness
                    .ack_applied(authority, &session.admitted, ack)
            }) {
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
    if command.command_type == COMMAND_TYPE_CHAT_INTENT {
        session
            .commands
            .mark_chat(command.command_id)
            .ok_or(ServeEnd::Disconnected)?;
    }
    session.admitted.continuity.next_command_id = session.commands.next_command_id();
    let forge_world_open = command.command_type == COMMAND_TYPE_FORGE_WORLD_OPEN;
    if forge_world_open
        && (!forge_world_open_selected(&session.admitted.continuity.selected_capabilities)
            || ForgeWorldOpenRequest::decode(command.payload).is_none())
    {
        session.reconcile_original_bank = false;
        return refuse_forge_before_input(stream, authority, session, command).await;
    }
    let selected_hotkey = command.command_type
        == oteryn_protocol_oteryn::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP
        && session
            .selected_capabilities
            .command_selected(command.command_type);
    // A covered replacement cannot claim a retained Bank command's ID. Reconcile
    // before its read-only probe, leaving ordinary command admission in place.
    let (early_bank, bank_permit) =
        if session.reconcile_original_bank && receipt_selected(session, command.command_type) {
            let Some(permit) = authority
                .enter_input(session.admitted.game_session_id)
                .await
            else {
                return Err(ServeEnd::Disconnected);
            };
            let outcome = reconcile_bank(authority, session, command).await?;
            let bank_permit = outcome.is_some().then_some(permit);
            (outcome, bank_permit)
        } else {
            (None, None)
        };
    let replayed = if early_bank.is_some() || session.reconcile_original_bank {
        None
    } else if let Some(replayed) = replayed {
        replayed
    } else {
        routing::receipt::replay(authority, &session.admitted, command).await
    };
    if let Some(mut dispatch) = replayed {
        session.sequence = session
            .sequence
            .checked_add(1)
            .ok_or(ServeEnd::Disconnected)?;
        session.admitted.continuity.server_sequence = session.sequence;
        let result = result::encode(session, command, &mut dispatch)?;
        session
            .commands
            .terminalize_with(command.command_id, &result, || {
                authority
                    .player_trade_terminalized(session.admitted.game_session_id, command.command_id)
            })
            .ok_or(ServeEnd::Disconnected)?;
        session.admitted.continuity.next_command_id = session.commands.next_command_id();
        outbound::write_frame(stream, &result)
            .await
            .map_err(|_| ServeEnd::Disconnected)?;
        if let Dispatch::Stash(reply) = dispatch {
            session.stash_rows = None;
            outbound::stash_delta(stream, session, &reply).await?;
        }
        return Ok(());
    }
    if limited && early_bank.is_none() && !session.reconcile_original_bank {
        if selected_hotkey {
            RejectionStage::Throttled.log(command.command_id);
        }
        let mut dispatch = if command.command_type == COMMAND_TYPE_FORGE_WORLD_OPEN {
            routing::forge_world_open::refusal(session.admitted, command.payload)
        } else {
            integrity::refusal(&session.selected_capabilities, command.command_type)
        };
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
    let replaced = if early_bank.is_some() {
        false
    } else {
        super::hotkey_equip::replaced(
            stream,
            authority,
            session,
            command,
            tokio::time::Instant::now().saturating_duration_since(received_at),
        )
        .await?
    };
    let mut input_permit = match bank_permit {
        Some(permit) => Some(permit),
        None => {
            authority
                .enter_input(session.admitted.game_session_id)
                .await
        }
    };
    let guard_deferred = early_bank.is_none()
        && input_permit.is_some()
        && !matches!(
            guards(authority, &mut session.admitted, command)
                .await
                .map_err(|end| {
                    if session.reconcile_original_bank {
                        end
                    } else {
                        retain_guard_refusal(&mut session.commands, &session.admitted, command, end)
                    }
                })?,
            GuardOutcome::Ready
        );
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
        && early_bank.is_none()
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
    let retained_bank = if session.reconcile_original_bank {
        if input_permit.is_none() {
            // The original operation remains pending when authority cannot reconcile it.
            return Err(ServeEnd::Disconnected);
        }
        reconcile_bank(authority, session, command).await?
    } else {
        early_bank
    };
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
        && retained_bank.is_none()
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
    let walk_target = retained_bank
        .is_none()
        .then(|| autowalk::target(session, command))
        .flatten();
    if input_permit.is_some()
        && retained_bank.is_none()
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
            || forge_world_open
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
    } else if forge_world_open && input_permit.is_none() {
        routing::forge_world_open::refusal(session.admitted, command.payload)
    } else if input_permit.is_none()
        && crate::gameplay_transport::item_forge::is_command(command.command_type)
    {
        integrity::refusal(&session.selected_capabilities, command.command_type)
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
                session.buffered = Some(BufferedStep {
                    frame,
                    due,
                    received_at,
                    paced: true,
                });
                authority.observe_gameplay_idle(session.admitted);
                return Ok(());
            }
            route::StepAction::Dispatch(dispatch) => dispatch,
        }
    } else if routing::npc_trade::packed_command(&session.selected_capabilities, command) {
        routing::npc_trade::retain_packed_trade(authority, &session.admitted, command)
            .ok_or(ServeEnd::Disconnected)?;
        // Keep the owner's result across holder waits and receipt reconciliation.
        start_route(stream, authority, session, command, &mut outcome).await?
    } else {
        match crate::gameplay_transport::detect_parked_command(start_route(
            stream,
            authority,
            session,
            command,
            &mut outcome,
        ))
        .await
        {
            Ok(dispatch) => dispatch?,
            Err(busy) => Dispatch::Retry(busy),
        }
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
                dispatch = match crate::gameplay_transport::detect_parked_command(start_route(
                    stream,
                    authority,
                    session,
                    command,
                    &mut outcome,
                ))
                .await
                {
                    Ok(dispatch) => dispatch?,
                    Err(busy) => Dispatch::Retry(busy),
                };
            }
            autowalk::WalkOutcome::Arrived | autowalk::WalkOutcome::Cancelled => {}
            autowalk::WalkOutcome::NoPath => no_path = true,
        }
    }
    if let Dispatch::Retry(crate::gameplay_transport::HolderBusy) = dispatch {
        if command.command_type == COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT {
            // These movement retries precede the step commit. If the transport
            // closes before redispatch, recovery can retain the step's refusal.
            session
                .commands
                .buffer_step(command)
                .ok_or(ServeEnd::Disconnected)?;
        }
        let received_at = tokio::time::Instant::now();
        session.buffered = Some(BufferedStep {
            frame,
            due: received_at + crate::gameplay_transport::HOLDER_RETRY_FLOOR,
            received_at,
            paced: false,
        });
        return Ok(());
    }
    check_pending_use_receipt(authority, session.admitted.game_session_id, command)?;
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
    // Encode typed guard refusals without running their post-dispatch effects.
    let result = if guard_deferred
        && matches!(dispatch, Dispatch::Unregistered)
        && session
            .selected_capabilities
            .command_selected(command.command_type)
    {
        let mut refusal = match command.command_type {
            _ if routing::npc_trade::packed_command(&session.selected_capabilities, command) => {
                let (status, payload) = packed_trade_rejection();
                Dispatch::Reply(status, payload)
            }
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
            oteryn_protocol_oteryn::daily_boost::COMMAND_TYPE_DAILY_BOOST_QUERY
            | oteryn_protocol_oteryn::party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY => {
                Dispatch::Reply(
                    crate::foundation::CommandStatus::Rejected,
                    oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL.to_vec(),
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

async fn refuse_forge_before_input(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    authority: &impl FreshAdmissionAuthority,
    session: &mut ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> Result<(), ServeEnd> {
    let mut dispatch = routing::forge_world_open::refusal(session.admitted, command.payload);
    session.sequence = session
        .sequence
        .checked_add(1)
        .ok_or(ServeEnd::Disconnected)?;
    session.admitted.continuity.server_sequence = session.sequence;
    let result = result::encode(session, command, &mut dispatch)?;
    outbound::finish(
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
    .await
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

pub(super) fn check_pending_use_receipt<A: FreshAdmissionAuthority>(
    authority: &A,
    session: GameSessionId,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> Result<(), ServeEnd> {
    // These routes use a typed refusal internally to stop legacy fallback.
    // An in-doubt mutation keeps its reservation for receipt recovery.
    if matches!(
        command.command_type,
        oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT
            | oteryn_protocol_oteryn::item_rotate::COMMAND_TYPE_ITEM_ROTATE
            | oteryn_protocol_oteryn::house_rotation::COMMAND
    ) && let Some(ledger) = authority.session_commands()
        && let Ok(id) = crate::foundation::CommandId::new(command.command_id)
        && ledger.awaiting_use_receipt(crate::foundation::CommandRef::new(session, id))
    {
        return Err(ServeEnd::Disconnected);
    }
    Ok(())
}

pub(super) enum GuardOutcome {
    Ready,
    HolderBusy,
    Deadline,
}

/// Make a known unissued packed buy replayable on the replacement stream.
pub(super) fn retain_guard_refusal(
    commands: &mut crate::gameplay_transport::session_ingress::SessionCommandStream,
    admitted: &AdmittedSession,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    end: ServeEnd,
) -> ServeEnd {
    if matches!(end, ServeEnd::ControlLost(_))
        && routing::npc_trade::packed_command(&admitted.continuity.selected_capabilities, command)
    {
        use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, encode_npc_intent_result};
        let _ = commands.cancel_undispatched(
            command.command_id,
            admitted.continuity.connection_generation,
            admitted.continuity.server_sequence,
            &encode_npc_intent_result(NpcIntentDisposition::Rejected),
        );
    }
    end
}

/// Keep holder contention distinct from lost authority in both command loops.
pub(super) async fn guards<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &mut AdmittedSession,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> Result<GuardOutcome, ServeEnd> {
    use crate::gameplay_transport::charm_progression::observe_guard;

    let house_input = match admitted.continuity.house_input_pending {
        Some(false) => Ok(()),
        pending => {
            let result = observe_guard(
                command.command_type,
                "house_transfer_input",
                authority.house_transfer_input(*admitted),
            )
            .await;
            if pending == Some(true) && result.is_ok() {
                admitted.continuity.house_input_pending = Some(false);
            }
            result
        }
    };
    let failure = match house_input {
        Err(error) => Some(("house_transfer_input", error)),
        Ok(()) => observe_guard(
            command.command_type,
            "activity_transfer_input",
            authority.activity_transfer_input(*admitted),
        )
        .await
        .err()
        .map(|error| ("activity_transfer_input", error)),
    };
    let Some((guard, error)) = failure else {
        return Ok(GuardOutcome::Ready);
    };
    let (kind, outcome) = match error {
        crate::durability::DurabilityError::RootUnavailable => {
            ("holder_busy", GuardOutcome::HolderBusy)
        }
        crate::durability::DurabilityError::RootPassDeadlineExceeded => {
            ("deadline", GuardOutcome::Deadline)
        }
        crate::durability::DurabilityError::SessionUseAuthorization(
            GameSessionUseAuthorizationErrorV1::StaleAuthority,
        ) => {
            return Err(ServeEnd::ControlLost(guard));
        }
        crate::durability::DurabilityError::Unavailable
        | crate::durability::DurabilityError::Database(_)
        | crate::durability::DurabilityError::CommitRejected
        | crate::durability::DurabilityError::CommitTransactionTimeout
            if crate::gameplay_transport::item_forge::is_command(command.command_type) =>
        {
            ("unavailable", GuardOutcome::Deadline)
        }
        _ if routing::npc_trade::packed_command(
            &admitted.continuity.selected_capabilities,
            command,
        ) =>
        {
            // These are input guard failures. The purchase writer has not run.
            ("storage_read_failed", GuardOutcome::Deadline)
        }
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
    Ok(outcome)
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod consumable_recovery_tests {
    #[test]
    fn kooldown_receipt_is_ordered_and_keeps_the_spell_lane_until_reset() {
        let durability = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../durability/src/durability/item_use/concoction/kooldown_aid.rs"
        ));
        let (_, current) = durability
            .split_once("async fn find_kooldown_aid_receipt")
            .unwrap_or_default();
        let (current, _) = current
            .split_once("pub async fn commit_kooldown_aid")
            .unwrap_or_default();
        let (_, locked) = current
            .split_once("match assert_item_only_fence(")
            .unwrap_or_default();
        assert!(locked.contains("let result = read_receipt("));
        assert!(
            !current
                .split_once("match assert_item_only_fence(")
                .is_some_and(|(before, _)| before.contains("read_receipt("))
        );

        let owner = include_str!("../../drome_cube_use/kooldown_aid.rs");
        let (_, recovery) = owner
            .split_once("Err(error) if item_use_commit_unknown(&error)")
            .unwrap_or_default();
        let (recovery, _) = recovery
            .split_once("Err(ItemUseError::Unavailable(_))")
            .unwrap_or_default();
        assert!(recovery.contains("current_kooldown_aid_receipt("));
        assert!(!recovery.contains("drop(permit"));
    }

    #[test]
    fn issued_consumables_preserve_the_use_ordinal_for_receipt_recovery() {
        let item_use = include_str!("../../item_use.rs");
        let (wealth, fluid) = item_use
            .split_once("async fn commit_fluid_at")
            .unwrap_or_default();
        let aid = include_str!("../../drome_cube_use/kooldown_aid.rs");
        for owner in [wealth, fluid, aid] {
            assert!(
                owner.contains("ConsumableSettlement::IssuedUnknown"),
                "issued consumables must leave the ordinal pending when receipt reads fail"
            );
        }
        let channel = include_str!("command.rs");
        let (_, channel) = channel
            .split_once("fn check_pending_use_receipt")
            .unwrap_or_default();
        let (guard, _) = channel.split_once("fn guards").unwrap_or_default();
        assert!(guard.contains("ledger.awaiting_use_receipt("));
        assert!(include_str!("house_transfer.rs").contains("check_pending_use_receipt("));
    }
}
