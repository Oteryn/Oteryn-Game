//! Decode, reserve and execute one command before producing its ordered output.

use super::*;
use crate::gameplay_transport::{
    forge_world_open::selected as forge_world_open_selected, hotkey_equip::RejectionStage,
};
use oteryn_protocol_oteryn::{
    chat::COMMAND_TYPE_CHAT_INTENT,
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
    let deadline = decode_wire_envelope(&input.frame)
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
        })
        .map(|budget| input.received_at + budget);
    let execution = start_execute_inner(stream, authority, session, input, replayed);
    if let Some(deadline) = deadline {
        return crate::gameplay_transport::within_operation(deadline, execution)
            .await
            .map_err(|_| ServeEnd::Disconnected)?;
    }
    execution.await
}

// Drop the construction frame before polling the future that owns the
// pre-dispatch hooks and command execution.
#[inline(never)]
fn start_execute_inner<'a, S, A>(
    stream: &'a mut S,
    authority: &'a A,
    session: &'a mut ServeState,
    input: inbound::Input,
    replayed: Option<Option<Dispatch>>,
) -> std::pin::Pin<Box<impl Future<Output = Result<(), ServeEnd>> + 'a>>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    Box::pin(execute_inner(stream, authority, session, input, replayed))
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
    use crate::gameplay_transport::session_ingress::CommandAction;
    let retry_bank = match session.commands.begin_command(
        command,
        &session.admitted,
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
        Ok(CommandAction::Replay(frame, binding)) => {
            if !buffered_original {
                session.integrity.admit().await;
            }
            session.admitted.continuity.server_sequence = session.sequence;
            let result = outbound::replay(
                stream,
                authority,
                &mut session.admitted,
                command.command_id,
                frame,
                &binding,
            )
            .await;
            session.sequence = session.admitted.continuity.server_sequence;
            return result;
        }
        Ok(CommandAction::Pending) => {
            if !buffered_original {
                session.integrity.admit().await;
            }
            return Ok(());
        }
        Ok(CommandAction::RetryBank) => true,
        Ok(CommandAction::Execute) => false,
    };
    session.admitted.continuity.next_command_id = session.commands.next_command_id();
    let forge_world_open = command.command_type == COMMAND_TYPE_FORGE_WORLD_OPEN;
    if !retry_bank
        && forge_world_open
        && (!forge_world_open_selected(&session.admitted.continuity.selected_capabilities)
            || ForgeWorldOpenRequest::decode(command.payload).is_none())
    {
        if !buffered_original {
            session.integrity.admit().await;
        }
        // Ingress has already handled retained and pending IDs. This refusal consumes
        // the first new ID on resume, so Bank reconciliation cannot move to its successor.
        session.reconcile_original_bank = false;
        return refuse_forge_before_input(stream, authority, session, command).await;
    }
    // Resolve the original Bank operation before probing a replacement's receipt.
    let mut bank_permit = if session.reconcile_original_bank {
        authority
            .enter_input(session.admitted.game_session_id)
            .await
    } else {
        None
    };
    let retained_bank = if session.reconcile_original_bank {
        let bank = if bank_permit.is_some() {
            authority
                .resume_npc_bank(
                    session.actor,
                    UseCommand {
                        game_session_id: session.admitted.game_session_id,
                        command_id: command.command_id,
                        item_fence: session.admitted.item_fence,
                    },
                )
                .await
        } else {
            None
        };
        if bank_permit.is_none() || bank.as_ref().is_some_and(|outcome| outcome.unknown) {
            drop(bank_permit);
            operator_event(&format!(
                "event=command_unavailable stage=retained_npc_receipt_unknown command_type={} command_id={}",
                command.command_type, command.command_id,
            ));
            let payload =
                result::unavailable_payload(command.command_type, session.selected_capabilities)?;
            return reject(
                stream,
                session,
                command.command_id,
                &payload,
                outbound::RejectionRetention::PendingBank,
            )
            .await;
        }
        session.reconcile_original_bank = false;
        if bank.is_some() {
            session
                .commands
                .bind_reconciled_bank(command.command_id)
                .ok_or(ServeEnd::Disconnected)?;
        }
        bank
    } else {
        None
    };
    if retained_bank.is_none() {
        drop(bank_permit.take());
        let replayed = match replayed {
            Some(replayed) => replayed,
            None => routing::receipt::replay(authority, &session.admitted, command).await,
        };
        if let Some(mut dispatch) = replayed {
            if !buffered_original {
                session.integrity.admit().await;
            }
            session.sequence = session
                .sequence
                .checked_add(1)
                .ok_or(ServeEnd::Disconnected)?;
            session.admitted.continuity.server_sequence = session.sequence;
            let result = result::encode(session, command, &mut dispatch)?;
            session
                .commands
                .terminalize_with(command.command_id, &result, || {
                    authority.player_trade_terminalized(
                        session.admitted.game_session_id,
                        command.command_id,
                    )
                })
                .ok_or(ServeEnd::Disconnected)?;
            session.admitted.continuity.next_command_id = session.commands.next_command_id();
            return outbound::write_frame(stream, &result)
                .await
                .map_err(|_| ServeEnd::Disconnected);
        }
    }
    // Charge the network command after the original or durable receipt probe.
    // The server's delayed step is never charged a second time.
    let limited = !buffered_original && session.integrity.admit().await;
    let command_selected = session
        .selected_capabilities
        .command_selected(command.command_type);
    if !command_selected && retained_bank.is_none() {
        let payload =
            result::unavailable_payload(command.command_type, session.selected_capabilities)?;
        return reject(
            stream,
            session,
            command.command_id,
            &payload,
            outbound::RejectionRetention::Terminal,
        )
        .await;
    }
    let selected_hotkey = command_selected
        && command.command_type == oteryn_protocol_oteryn::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP;
    // A retained unknown Bank operation must reconcile its original outcome. Rejecting it
    // here could hide committed money work. A replay above always keeps its retained result.
    if limited && retained_bank.is_none() {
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
    // Coalesce before obtaining the input permit. A retained original Bank lookup
    // never runs the replacement's coalescing or input effects.
    let replaced = retained_bank.is_none()
        && super::hotkey_equip::replaced(
            stream,
            authority,
            session,
            command,
            tokio::time::Instant::now().saturating_duration_since(received_at),
        )
        .await?;
    let mut input_permit = if retained_bank.is_some() {
        bank_permit
    } else {
        authority
            .enter_input(session.admitted.game_session_id)
            .await
    };
    if retained_bank.is_none() {
        let input_unavailable = input_permit.is_none();
        let guard = if input_unavailable || retry_bank || !command_selected {
            GuardOutcome::Unavailable
        } else {
            guards(authority, &mut session.admitted, command).await
        };
        // The Forge client decodes its Busy status from an accepted domain reply.
        if forge_world_open && (input_unavailable || guard == GuardOutcome::Busy) {
            drop(input_permit);
            return refuse_forge_before_input(stream, authority, session, command).await;
        }
        if guard != GuardOutcome::Ready
            || !training_ready(authority, session.admitted, command).await
        {
            drop(input_permit);
            if selected_hotkey && input_unavailable {
                RejectionStage::InputUnavailable.log(command.command_id);
            }
            let payload =
                result::unavailable_payload(command.command_type, session.selected_capabilities)?;
            return reject(
                stream,
                session,
                command.command_id,
                &payload,
                outbound::RejectionRetention::Terminal,
            )
            .await;
        }
        if command.command_type
            == oteryn_protocol_oteryn::house_transfer::COMMAND_TYPE_HOUSE_TRANSFER
        {
            return super::house_transfer::execute(
                stream,
                authority,
                session,
                command,
                input_permit,
            )
            .await;
        }
    }
    if command.command_type == COMMAND_TYPE_CHAT_INTENT && retained_bank.is_none() {
        session
            .commands
            .mark_chat(command.command_id)
            .ok_or(ServeEnd::Disconnected)?;
    }
    // Count a newly received action once, never its retained replay or delayed step.
    let activity_at = authority.gameplay_idle_now();
    let gameplay_activity = !buffered_original
        && retained_bank.is_none()
        && super::super::gameplay_idle::meaningful(
            command,
            session.selected_capabilities.as_slice(),
        );
    let mut outcome = CommandOutcome {
        second_logout: false,
        lost_while_logging_out: false,
        npc_relocation: None,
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
    let result = result::encode(session, command, &mut dispatch)?;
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

async fn reject(
    stream: &mut (impl AsyncWrite + Unpin),
    session: &mut ServeState,
    command_id: u64,
    payload: &[u8],
    retention: outbound::RejectionRetention,
) -> Result<(), ServeEnd> {
    session.admitted.continuity.server_sequence = session.sequence;
    let result = outbound::reject_parked_or_unavailable(
        stream,
        &mut session.admitted,
        &mut session.commands,
        command_id,
        payload,
        retention,
    )
    .await;
    session.sequence = session.admitted.continuity.server_sequence;
    result
}

pub(super) async fn training_ready(
    authority: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> bool {
    use oteryn_protocol_oteryn::loop_training::{
        COMMAND_TYPE_OFFLINE_TRAINING_CHOOSE, decode_offline_training_skill,
    };
    (command.command_type == COMMAND_TYPE_OFFLINE_TRAINING_CHOOSE
        && decode_offline_training_skill(command.payload).is_err())
        || authority
            .training_activity(admitted, command.command_type)
            .await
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum GuardOutcome {
    Ready,
    Busy,
    Unavailable,
}

/// Prove the input's current transfer ownership before dispatch.
pub(super) async fn guards<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &mut AdmittedSession,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> GuardOutcome {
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
        return GuardOutcome::Ready;
    };
    let (kind, outcome) = match error {
        crate::durability::DurabilityError::RootUnavailable => ("holder_busy", GuardOutcome::Busy),
        crate::durability::DurabilityError::RootPassDeadlineExceeded => {
            ("deadline", GuardOutcome::Busy)
        }
        _ => ("unavailable", GuardOutcome::Unavailable),
    };
    operator_event(&format!(
        "event=command_guard_refused guard={guard} kind={kind} command_type={} command_id={}",
        command.command_type, command.command_id,
    ));
    outcome
}
