//! Decode, reserve and execute one command before producing its ordered output.

use super::*;
use crate::gameplay_transport::hotkey_equip::RejectionStage;
use oteryn_protocol_oteryn::chat::{COMMAND_TYPE_CHAT_INTENT, ChatDisposition};
use std::cell::Cell;
use std::fmt::Display;
use tokio::time::Instant;

tokio::task_local! {
    static DISCONNECT_COMMAND: Cell<Option<(u64, Instant)>>;
}

pub(super) fn disconnected(source: &'static str, error: impl Display) -> ServeEnd {
    // Shared refresh and write paths also run between commands. Only label failures
    // belonging to the command future, even if Tokio moves it to another thread.
    if let Ok(Some((command_id, started))) = DISCONNECT_COMMAND.try_with(Cell::get) {
        let error = error.to_string();
        // Keep only the kind of a typed error, without its arguments or message.
        let kind = error
            .split(['(', '{', ' '])
            .next()
            .filter(|kind| !kind.is_empty());
        operator_event(&format!(
            "event=serve_disconnect source={source} command_id={command_id} elapsed_ms={} error={}",
            started.elapsed().as_millis(),
            kind.unwrap_or("error"),
        ));
    }
    ServeEnd::Disconnected
}
use oteryn_protocol_oteryn::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP;

pub(super) struct CommandOutcome {
    pub(super) second_logout: bool,
    pub(super) lost_while_logging_out: bool,
    pub(super) npc_relocation: Option<WorldSpatialObservation>,
    pub(super) training_logged_out: bool,
}

pub(super) fn execute<'a, S, A>(
    stream: &'a mut S,
    authority: &'a A,
    session: &'a mut ServeState,
    input: inbound::Input,
) -> impl std::future::Future<Output = Result<(), ServeEnd>> + 'a
where
    S: AsyncRead + AsyncWrite + Unpin + 'a,
    A: FreshAdmissionAuthority + 'a,
{
    DISCONNECT_COMMAND.scope(
        Cell::new(None),
        execute_inner(stream, authority, session, input),
    )
}

async fn execute_inner<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    input: inbound::Input,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    let started = Instant::now();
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
    DISCONNECT_COMMAND.with(|context| context.set(Some((command.command_id, started))));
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
                return Err(disconnected(
                    "command.execute.replay_write",
                    format_args!("{:?}", error.kind()),
                ));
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
            .ok_or_else(|| disconnected("command.execute.throttled_sequence", "none"))?;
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
    let deferral = if input_permit.is_some() {
        guards(authority, &mut session.admitted, command).await?
    } else {
        None
    };
    let guard_deferred = deferral.is_some();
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
        return Err(disconnected("command.execute.bank_permit", "none"));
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
            return Err(disconnected("command.execute.bank_unknown", "unknown"));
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
        return Err(disconnected(
            "command.execute.training_activity",
            "unavailable",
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
                    .ok_or_else(|| disconnected("command.execute.buffer_step", "none"))?;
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
    let busy_payload = if matches!(dispatch, Dispatch::Unregistered) {
        busy_refusal(
            deferral,
            session.selected_capabilities,
            command.command_type,
        )
    } else {
        None
    };
    // The STEP itself is already committed even if its follow-up callback is uncertain.
    // USE has no terminal effect result until the callback receipt is reconciled.
    if command.command_type == oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT
        && busy_payload.is_none()
        && authority
            .quest_callback_unresolved(session.admitted.game_session_id)
            .await
    {
        return Err(disconnected("command.execute.quest_callback", "unresolved"));
    }
    dispatch = bank_inventory(authority, session, dispatch).await?;
    drop(input_permit);
    if matches!(dispatch, Dispatch::Appearance(None) | Dispatch::House(None)) {
        return Err(disconnected(
            "command.execute.appearance_or_house_none",
            "none",
        ));
    }
    if matches!(dispatch, Dispatch::Vip(None)) {
        return Err(disconnected("command.execute.vip_none", "none"));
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
        return Err(disconnected("command.execute.result_sequence", "none"));
    };
    #[cfg(feature = "qualification-cast-evidence")]
    if command.command_type
        == oteryn_protocol_oteryn::raid_schedule::COMMAND_TYPE_RAID_SCHEDULE_QUERY
        && matches!(
            &dispatch,
            Dispatch::Reply(crate::foundation::CommandStatus::Accepted, _)
        )
    {
        operator_event(&format!(
            "event=raid_result_sequence session={:032x} command_id={} server_sequence={result_sequence}",
            u128::from_be_bytes(*session.admitted.game_session_id.as_bytes()),
            command.command_id,
        ));
    }
    session.sequence = result_sequence;
    session.admitted.continuity.server_sequence = session.sequence;
    outcome.training_logged_out =
        matches!(&dispatch, Dispatch::Training(result) if result.disposition == 3);
    // Encode a typed refusal without running STEP or CHAT post-dispatch effects.
    let result = if let Some(payload) = busy_payload {
        result::encode(
            session,
            command,
            &mut Dispatch::Reply(crate::foundation::CommandStatus::Rejected, payload),
        )?
    } else if guard_deferred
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
        .ok_or_else(|| disconnected("command.execute.no_path_notice", "none"))?;
    }
    Ok(())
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
                        return Err(disconnected(
                            "command.bank_inventory.observe_inventory",
                            "none",
                        ));
                    };
                    let delta = view.inventory_committed(inventory).map_err(|error| {
                        disconnected(
                            "command.bank_inventory.inventory_committed",
                            format_args!("{error:?}"),
                        )
                    })?;
                    session.admitted.continuity.item_view = view.continuity();
                    deltas.extend(delta);
                }
                Dispatch::NpcTrade(disposition, update, deltas)
            }
            other => other,
        },
    )
}

#[derive(Clone, Copy)]
pub(super) enum GuardDeferral {
    HolderBusy,
    Deadline,
}

pub(super) fn busy_refusal(
    deferral: Option<GuardDeferral>,
    selected: SelectedCapabilities,
    command_type: u32,
) -> Option<Vec<u8>> {
    (matches!(deferral, Some(GuardDeferral::HolderBusy))
        && selected.command_selected(command_type)
        && (matches!(
            command_type,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
                | oteryn_protocol_oteryn::house_transfer::COMMAND_TYPE_HOUSE_TRANSFER
        ) || route::REGISTERED_ROUTES
            .iter()
            .any(|&(kind, _)| kind == command_type)))
    .then(|| oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL.to_vec())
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
) -> Result<Option<GuardDeferral>, ServeEnd> {
    let generation = admitted.continuity.connection_generation;
    let logout = command.command_type == COMMAND_TYPE_LOGOUT_INTENT
        && admitted
            .continuity
            .selected_capabilities
            .command_selected(command.command_type)
        && decode_logout_intent(command.payload).is_ok();
    let guards = input_guards(authority, admitted, command);
    if logout {
        crate::gameplay_transport::logout::with_logout_command(
            generation,
            command.command_id,
            guards,
        )
        .await
    } else {
        guards.await
    }
}

async fn input_guards<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &mut AdmittedSession,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> Result<Option<GuardDeferral>, ServeEnd> {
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
        return Ok(None);
    };
    let (deferral, kind) = match error {
        crate::durability::DurabilityError::RootUnavailable => {
            (GuardDeferral::HolderBusy, "holder_busy")
        }
        crate::durability::DurabilityError::RootPassDeadlineExceeded => {
            (GuardDeferral::Deadline, "deadline")
        }
        _ => {
            operator_event(&format!(
                "event=command_guard_failed guard={guard} command_type={} command_id={}",
                command.command_type, command.command_id,
            ));
            return Err(disconnected(
                "command.guards.input",
                format_args!("{error:?}"),
            ));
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
    Ok(Some(deferral))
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
