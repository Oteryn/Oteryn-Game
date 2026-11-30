//! Capability 92 framing; only a completed login snapshot consumes the MOTD receipt.
use super::*;
use oteryn_protocol_oteryn::zones_nologout::*;

pub(super) fn snapshot<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
) -> Option<Result<crate::gameplay_transport::item_view::ItemViewSnapshotDomain, ()>> {
    if !selected(admitted) {
        return None;
    }
    let text = authority.server_motd();
    let payload = if admitted.continuity.server_motd_sent || text.is_empty() {
        vec![8, 1]
    } else {
        match encode_server_message(&ServerMessage::StatusText(text.into())) {
            Ok(bytes) => bytes,
            Err(_) => return Some(Err(())),
        }
    };
    Some(Ok(
        crate::gameplay_transport::item_view::ItemViewSnapshotDomain {
            domain_id: STATE_DOMAIN_SERVER_MESSAGES,
            revision: admitted.continuity.server_message_revision,
            snapshot_type: 1,
            payload,
        },
    ))
}

fn selected(admitted: &AdmittedSession) -> bool {
    admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_ZONES_NOLOGOUT_V1)
}

pub(super) fn delivered(admitted: &mut AdmittedSession) {
    if selected(admitted) {
        admitted.continuity.server_motd_sent = true;
    }
}

pub(super) async fn emit<S: AsyncWrite + Unpin>(
    stream: &mut S,
    admitted: &mut AdmittedSession,
    sequence: &mut u64,
    text: &str,
) -> Option<()> {
    emit_message(
        stream,
        admitted,
        sequence,
        &ServerMessage::StatusText(text.into()),
    )
    .await
}

pub(in crate::gameplay_transport) async fn drain<
    S: AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
>(
    stream: &mut S,
    authority: &A,
    admitted: &mut AdmittedSession,
    sequence: &mut u64,
) -> Option<()> {
    if !selected(admitted) {
        return Some(());
    }
    // Bound one outbound turn even if new publications arrive while it writes.
    for _ in 0..oteryn_gameplay_encounter_rules::raid::MAX_ANNOUNCEMENTS {
        let Some(message) = authority.take_server_notice(*admitted) else {
            break;
        };
        emit_notification(stream, admitted, sequence, &message).await?;
    }
    Some(())
}

pub(super) async fn emit_message<S: AsyncWrite + Unpin>(
    stream: &mut S,
    admitted: &mut AdmittedSession,
    sequence: &mut u64,
    message: &ServerMessage,
) -> Option<()> {
    emit_notification(stream, admitted, sequence, &message.clone().into()).await
}

pub(in crate::gameplay_transport) async fn emit_notification<S: AsyncWrite + Unpin>(
    stream: &mut S,
    admitted: &mut AdmittedSession,
    sequence: &mut u64,
    notice: &ServerNotification,
) -> Option<()> {
    if !selected(admitted) {
        return Some(());
    }
    if let ServerMessage::PartyLoot(loot) = &notice.message {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_PARTY_LOOT_NOTICE_V1)
        {
            return Some(());
        }
        return emit_state_delta(stream, admitted, sequence, |generation, seq, base, new| {
            encode_party_loot_delta(generation, seq, base, new, loot).ok()
        })
        .await;
    }
    if matches!(notice.message, ServerMessage::BossDefeated(_))
        && !admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_BOSS_DEFEATED_V1)
    {
        return Some(());
    }
    let payload = if admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_SERVER_MESSAGE_CATEGORY_V1)
    {
        encode_server_notification(notice)
    } else {
        encode_server_message(&notice.message)
    }
    .ok()?;
    emit_delta(stream, admitted, sequence, 1, &payload).await
}

pub(super) async fn emit_delta<S: AsyncWrite + Unpin>(
    stream: &mut S,
    admitted: &mut AdmittedSession,
    sequence: &mut u64,
    delta_type: u32,
    payload: &[u8],
) -> Option<()> {
    emit_state_delta(stream, admitted, sequence, |generation, seq, base, new| {
        encode_state_delta(
            generation,
            seq,
            STATE_DOMAIN_SERVER_MESSAGES,
            base,
            new,
            delta_type,
            payload,
        )
        .ok()
    })
    .await
}

async fn emit_state_delta<S: AsyncWrite + Unpin>(
    stream: &mut S,
    admitted: &mut AdmittedSession,
    sequence: &mut u64,
    encode: impl FnOnce(u64, u64, u64, u64) -> Option<Vec<u8>>,
) -> Option<()> {
    let next_sequence = sequence.checked_add(1)?;
    let revision = admitted.continuity.server_message_revision;
    let next_revision = revision.checked_add(1)?;
    let frame = encode(
        admitted.continuity.connection_generation,
        next_sequence,
        revision,
        next_revision,
    )?;
    write_frame(stream, &frame).await.ok()?;
    *sequence = next_sequence;
    admitted.continuity.server_sequence = next_sequence;
    admitted.continuity.server_message_revision = next_revision;
    Some(())
}

#[cfg(test)]
#[path = "zones_nologout_raid_tests.rs"]
mod tests;
