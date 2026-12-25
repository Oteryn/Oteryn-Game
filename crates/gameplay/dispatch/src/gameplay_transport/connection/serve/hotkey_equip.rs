//! Crystal 201189f game.cpp:3718-3732 / player.cpp:3038-3054 replaces the
//! pending ordinary action. Keep CommandIds ordered: a superseded press receives
//! the existing rejection result before its successor enters command ingress.
use super::*;
use oteryn_protocol_oteryn::hotkey_equip::{
    CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1, COMMAND_TYPE_HOTKEY_EQUIP, TieredRequest,
};

pub(super) async fn replaced<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    queued_for: std::time::Duration,
) -> Result<bool, ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    if command.command_type != COMMAND_TYPE_HOTKEY_EQUIP
        || !session
            .selected_capabilities
            .command_selected(command.command_type)
    {
        return Ok(false);
    }
    let tiered = session
        .selected_capabilities
        .contains(CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1);
    let Some(TieredRequest { request, .. }) =
        TieredRequest::decode_selected(tiered, command.payload)
    else {
        return Ok(false);
    };
    let Some(delay) = authority
        .hotkey_equip_wait(
            session.actor,
            use_command(session, command.command_id),
            request,
            queued_for,
        )
        .await
    else {
        return Ok(false);
    };
    if delay.is_zero() {
        return Ok(false);
    }
    let due = tokio::time::Instant::now() + delay.saturating_sub(queued_for);
    // Nor what memory answered: its receipt comes with the save.
    if authority
        .moved_from_memory(session.actor, use_command(session, command.command_id))
        .await
    {
        return Ok(false);
    }
    // A recovered command may already have committed. Never replace durable truth.
    if !matches!(
        authority
            .committed_equipment_move(session.actor, use_command(session, command.command_id))
            .await,
        crate::gameplay_transport::ReceiptOutcome::NotIssued
    ) {
        return Ok(false);
    }
    // Ammunition hotkeys commit through the existing container move owner.
    // Its receipt is equally final and must survive pending-action replacement.
    if !matches!(
        authority
            .committed_loop_move(session.actor, use_command(session, command.command_id))
            .await,
        crate::gameplay_transport::ReceiptOutcome::NotIssued
    ) {
        return Ok(false);
    }
    loop {
        let (input, previously_held) = if let Some(input) = session.held.pop_front() {
            (input, true)
        } else {
            let Ok(frame) = tokio::time::timeout_at(due, session.frames.next(stream)).await else {
                return Ok(false);
            };
            let Ok(frame) = frame else {
                // Preserve execution before EOF for the pending equip.
                #[cfg(test)]
                crate::gameplay_transport::listener::reconnect_checkpoint(
                    crate::gameplay_transport::listener::ReconnectCheckpoint::HotkeyEof,
                )
                .await;
                tokio::time::sleep_until(due).await;
                return Ok(false);
            };
            ((frame, false, tokio::time::Instant::now()), false)
        };
        let frame = &input.0;
        match command_session_matches(frame, session.admitted, session.require_session_binding) {
            Ok(false) => continue,
            Ok(true) => {}
            Err(error) => return Err(close(stream, session.admitted, error).await),
        }
        if !previously_held
            && let Ok(envelope) = decode_wire_envelope(frame)
            && session.liveness.answers_previous_scope(&envelope)
        {
            continue;
        }
        if !previously_held
            && let Ok(envelope) = decode_wire_envelope(frame)
            && envelope.connection_generation() == session.generation
            && envelope.message_type() == MessageType::LivenessAck
        {
            if let Err(error) = envelope.liveness_ack(session.generation).and_then(|ack| {
                session
                    .liveness
                    .ack_applied(authority, &session.admitted, ack)
            }) {
                return Err(close(stream, session.admitted, error).await);
            }
            continue;
        }
        match Box::pin(super::route::consume_waiting_duplicate(
            stream, authority, session, frame,
        ))
        .await
        {
            Ok(true) => {
                if !previously_held && tokio::time::Instant::now() >= due {
                    return Ok(false);
                }
                continue;
            }
            Ok(false) => {}
            Err(end) => {
                // Settle the unissued equip for resume after a failed replay.
                if let Some((status, payload)) = super::discarded_guard_refusal(
                    session.selected_capabilities,
                    COMMAND_TYPE_HOTKEY_EQUIP,
                    None,
                ) {
                    let _ = outbound::reject_parked_or_unavailable(
                        &mut tokio::io::sink(),
                        &mut session.admitted,
                        &mut session.commands,
                        command.command_id,
                        &payload,
                        status,
                    )
                    .await;
                    session.sequence = session.admitted.continuity.server_sequence;
                }
                return Err(end);
            }
        }
        let replaced = tokio::time::Instant::now() < due
            && is_replacement(authority, session, command.command_id, frame).await;
        // Return the first fresh input to ordinary dispatch in wire order.
        session.held.push_front(input);
        if !replaced {
            tokio::time::sleep_until(due).await;
        }
        return Ok(replaced);
    }
}

fn use_command(session: &ServeState, command_id: u64) -> UseCommand {
    UseCommand {
        game_session_id: session.admitted.game_session_id,
        command_id,
        item_fence: session.admitted.item_fence,
    }
}

async fn is_replacement<A: FreshAdmissionAuthority>(
    authority: &A,
    session: &ServeState,
    current: u64,
    frame: &[u8],
) -> bool {
    if !matches!(
        command_session_matches(frame, session.admitted, session.require_session_binding),
        Ok(true)
    ) {
        return false;
    }
    let Ok(envelope) = decode_wire_envelope(frame) else {
        return false;
    };
    let Ok(command) = envelope.client_command(session.generation) else {
        return false;
    };
    if Some(command.command_id) != current.checked_add(1)
        || command.command_type != COMMAND_TYPE_HOTKEY_EQUIP
        || !matches!(
            super::command::selected_for_controller(authority, session.admitted, command).await,
            Ok(true)
        )
    {
        return false;
    }
    let tiered = session
        .selected_capabilities
        .contains(CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1);
    let Some(TieredRequest { request, .. }) =
        TieredRequest::decode_selected(tiered, command.payload)
    else {
        return false;
    };
    authority
        .hotkey_equip_wait(
            session.actor,
            use_command(session, command.command_id),
            request,
            std::time::Duration::ZERO,
        )
        .await
        .is_some()
}
