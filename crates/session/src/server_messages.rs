//! Selected domain-57 messages; transient raid announcements are never replayed on join.
//! Capability 576 adds type 2 Party join and leave notices on the same domain revision; 754 adds
//! invitation and disband notices to them.
use super::*;
use oteryn_protocol_oteryn::zones_nologout::{
    CAPABILITY_PARTY_LOOT_NOTICE_V1, CAPABILITY_SERVER_MESSAGE_CATEGORY_V1,
    CAPABILITY_ZONES_NOLOGOUT_V1, DELTA_TYPE_PARTY_LOOT_NOTICE_V1, SERVER_MESSAGES_EMPTY_SNAPSHOT,
    STATE_DOMAIN_SERVER_MESSAGES, decode_party_loot_notice, decode_server_message,
    decode_server_notification,
};

pub(super) fn is_party_loot(event: &SessionEvent) -> bool {
    matches!(event, SessionEvent::ServerMessage(delta)
        if matches!(delta.value, ServerMessage::PartyLoot(_)))
}

/// A category is queued only in front of its own message and shares that message's queue slot.
pub(super) fn is_category(event: &SessionEvent) -> bool {
    matches!(event, SessionEvent::ServerMessageCategory(_))
}

pub(super) fn validate_join(
    selected: &[u32],
    snapshots: &[GatedSnapshot],
    sequence: u64,
) -> Result<Vec<SessionEvent>, SessionError> {
    if !selected.contains(&CAPABILITY_ZONES_NOLOGOUT_V1) {
        return Ok(Vec::new());
    }
    let snapshot = snapshots
        .iter()
        .find(|row| row.domain_id == STATE_DOMAIN_SERVER_MESSAGES)
        .ok_or(SessionError::MissingDomain(STATE_DOMAIN_SERVER_MESSAGES))?;
    if snapshot.snapshot_type != 1 {
        return Err(SessionError::Protocol(
            FoundationProtocolError::MalformedFrame,
        ));
    }
    if snapshot.payload == SERVER_MESSAGES_EMPTY_SNAPSHOT {
        return Ok(Vec::new());
    }
    let value = decode_server_message(&snapshot.payload)
        .map_err(|_| SessionError::Protocol(FoundationProtocolError::MalformedFrame))?;
    if !matches!(value, ServerMessage::StatusText(_)) {
        return Err(SessionError::Protocol(
            FoundationProtocolError::MalformedFrame,
        ));
    }
    Ok(vec![SessionEvent::ServerMessage(AppliedDelta {
        server_sequence: sequence,
        base_revision: snapshot.revision,
        new_revision: snapshot.revision,
        value,
    })])
}

pub(super) fn apply<S: SessionStream>(
    session: &mut Session<S>,
    sequence: u64,
    payload: &[u8],
) -> Result<SessionEvent, SessionError> {
    if !session.is_selected(CAPABILITY_ZONES_NOLOGOUT_V1) {
        return Err(SessionError::UnselectedDomain {
            domain_id: STATE_DOMAIN_SERVER_MESSAGES,
        });
    }
    let selected_capabilities = &session.selected_capabilities;
    let party_notices = session.is_selected(party::CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1);
    let loot_notices = session.is_selected(CAPABILITY_PARTY_LOOT_NOTICE_V1);
    let delta = decode_state_delta(payload)?;
    let entry = session
        .gated_revisions
        .iter_mut()
        .find(|(id, _)| *id == STATE_DOMAIN_SERVER_MESSAGES)
        .ok_or(SessionError::MissingDomain(STATE_DOMAIN_SERVER_MESSAGES))?;
    if delta.delta_type == party::DELTA_TYPE_PARTY_MEMBERSHIP_NOTICE_V1 {
        if !party_notices {
            return Err(SessionError::CapabilityNotSelected {
                capability: party::CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1,
            });
        }
        check_delta(
            &delta,
            party::DELTA_TYPE_PARTY_MEMBERSHIP_NOTICE_V1,
            entry.1,
        )?;
        let decode =
            if selected_capabilities.contains(&party::CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V2) {
                party::decode_party_membership_notice_v2
            } else {
                party::decode_party_membership_notice
            };
        let value = decode(delta.payload)
            .map_err(|_| SessionError::Protocol(FoundationProtocolError::MalformedFrame))?;
        entry.1 = delta.new_revision;
        return Ok(SessionEvent::PartyMembershipNotice(AppliedDelta {
            server_sequence: sequence,
            base_revision: delta.base_revision,
            new_revision: delta.new_revision,
            value,
        }));
    }
    let mut category = ServerMessageCategory::Default;
    let value = if delta.delta_type == DELTA_TYPE_PARTY_LOOT_NOTICE_V1 {
        if !loot_notices {
            return Err(SessionError::CapabilityNotSelected {
                capability: CAPABILITY_PARTY_LOOT_NOTICE_V1,
            });
        }
        check_delta(&delta, DELTA_TYPE_PARTY_LOOT_NOTICE_V1, entry.1)?;
        decode_party_loot_notice(delta.payload).map(|mut notice| {
            notice.dropped_tracker_fragments = delta.dropped_party_loot_tracker_fragments;
            ServerMessage::PartyLoot(notice)
        })
    } else {
        check_delta(&delta, 1, entry.1)?;
        decode_server_notification(delta.payload).map(|notice| {
            category = notice.category;
            notice.message
        })
    }
    .map_err(|_| SessionError::Protocol(FoundationProtocolError::MalformedFrame))?;
    if let Some(capability) = value.required_capability()
        && !selected_capabilities.contains(&capability)
    {
        return Err(SessionError::CapabilityNotSelected { capability });
    }
    entry.1 = delta.new_revision;
    if category != ServerMessageCategory::Default
        && session.is_selected(CAPABILITY_SERVER_MESSAGE_CATEGORY_V1)
    {
        session.queue_event(SessionEvent::ServerMessageCategory(AppliedDelta {
            server_sequence: sequence,
            base_revision: delta.base_revision,
            new_revision: delta.new_revision,
            value: category,
        }))?;
    }
    Ok(SessionEvent::ServerMessage(AppliedDelta {
        server_sequence: sequence,
        base_revision: delta.base_revision,
        new_revision: delta.new_revision,
        value,
    }))
}
