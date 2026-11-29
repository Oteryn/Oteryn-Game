#[test]
fn raids_global_server_messages_reach_typed_events_in_order_only_when_selected() -> Result<(), BoxError> {
    use oteryn_protocol_oteryn::zones_nologout::{ServerMessage, encode_server_message};
    assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&92));
    // P-C03 negotiates the raid query; global raid messages remain owned by 92.
    assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&149));
    block_on(async {
        for selected in [false, true] {
            let (client, mut server) = tokio::io::duplex(64 * 1024);
            let peer = tokio::spawn(async move {
                let raw = if selected { vec![(57, 0, 1, vec![8, 1])] } else { Vec::new() };
                join_peer_with(&mut server, &[92], if selected { &[92] } else { &[] },
                    &[], (SNAPSHOT_TYPE_WORLD_SPATIAL_V1, spatial(0)), &raw).await?;
                read_frame(&mut server).await?;
                for (index, message) in [
                    ServerMessage::StatusText("Status".into()),
                    ServerMessage::Warning("A raid approaches.".into()),
                    ServerMessage::Advance("The creatures have arrived.".into()),
                ].into_iter().enumerate() {
                    let index = u64::try_from(index)?;
                    let payload = encode_server_message(&message).map_err(|error| format!("{error:?}"))?;
                    write_frame(&mut server, &encode_state_delta(1, 41 + index, 57, index, index + 1, 1, &payload)?).await?;
                }
                write_frame(&mut server, &encode_command_result(1, 44, 7, CommandStatus::Accepted,
                    &encode_step_result(StepDisposition::Blocked))?).await?;
                Ok::<(), BoxError>(())
            });
            let mut session = Session::admit(client, admission_with(&[92])?).await?;
            let step = session.step(StepDirection::North).await;
            peer.await??;
            if selected {
                assert_eq!(step?.disposition, StepDisposition::Blocked);
                let events = session.take_events();
                assert_eq!(events.len(), 3);
                assert!(matches!(&events[0], SessionEvent::ServerMessage(delta)
                    if delta.base_revision == 0 && delta.new_revision == 1
                    && delta.value == ServerMessage::StatusText("Status".into())));
                assert!(matches!(&events[1], SessionEvent::ServerMessage(delta)
                    if delta.value == ServerMessage::Warning("A raid approaches.".into())));
                assert!(matches!(&events[2], SessionEvent::ServerMessage(delta)
                    if delta.value == ServerMessage::Advance("The creatures have arrived.".into())));
                assert!(events.iter().all(|event| event.domain_id() == 57));
            } else {
                assert!(matches!(step, Err(SessionError::UnselectedDomain { domain_id: 57 })));
            }
        }
        Ok(())
    })?
}

#[test]
fn raids_global_server_message_join_accepts_only_empty_or_status_snapshot() -> Result<(), BoxError> {
    use oteryn_protocol_oteryn::zones_nologout::{ServerMessage, encode_server_message};
    let row = |snapshot_type, payload| GatedSnapshot { domain_id: 57, revision: 0, snapshot_type, payload };
    assert!(matches!(server_messages::validate_join(&[92], &[], 40), Err(SessionError::MissingDomain(57))));
    assert!(server_messages::validate_join(&[92], &[row(2, vec![8, 1])], 40).is_err());
    assert!(server_messages::validate_join(&[92], &[row(1, vec![8, 1])], 40)?.is_empty());
    let status = encode_server_message(&ServerMessage::StatusText("Welcome".into())).map_err(|error| format!("{error:?}"))?;
    let events = server_messages::validate_join(&[92], &[row(1, status)], 40)?;
    assert!(matches!(events.as_slice(), [SessionEvent::ServerMessage(delta)]
        if delta.server_sequence == 40 && delta.value == ServerMessage::StatusText("Welcome".into())));
    let warning = encode_server_message(&ServerMessage::Warning("Old raid".into())).map_err(|error| format!("{error:?}"))?;
    assert!(server_messages::validate_join(&[92], &[row(1, warning)], 40).is_err());
    Ok(())
}

#[test]
fn raids_global_server_message_decode_and_revision_failures_do_not_advance() -> Result<(), BoxError> {
    use oteryn_protocol_oteryn::zones_nologout::{ServerMessage, encode_server_message};
    block_on(async {
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let peer = tokio::spawn(async move {
            join_peer_with(&mut server, &[92], &[92], &[],
                (SNAPSHOT_TYPE_WORLD_SPATIAL_V1, spatial(0)), &[(57, 0, 1, vec![8, 1])]).await
        });
        let mut session = Session::admit(client, admission_with(&[92])?).await?;
        peer.await??;
        let valid = encode_server_message(&ServerMessage::Advance("Arrived".into())).map_err(|error| format!("{error:?}"))?;
        let payload = |base, new, kind, bytes: &[u8]| -> Result<Vec<u8>, BoxError> {
            let frame = encode_state_delta(1, 41, 57, base, new, kind, bytes)?;
            Ok(decode_wire_envelope(&frame)?.payload().to_vec())
        };
        assert!(session.apply_state_delta(41, &payload(0, 1, 1, &[8, 1, 26, 0])?).is_err());
        assert!(session.apply_state_delta(41, &payload(0, 1, 2, &valid)?).is_err());
        let event = session.apply_state_delta(41, &payload(0, 1, 1, &valid)?)?;
        assert!(matches!(event, SessionEvent::ServerMessage(delta) if delta.new_revision == 1));
        assert!(session.apply_state_delta(42, &payload(0, 1, 1, &valid)?).is_err());
        assert_eq!(session.gated_revisions.iter().find(|(id, _)| *id == 57).map(|(_, revision)| *revision), Some(1));
        Ok(())
    })?
}

#[test]
fn party_membership_notices_share_the_domain_57_revision_only_when_selected() -> Result<(), BoxError> {
    use oteryn_protocol_oteryn::party::{
        CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1, PartyMembershipChange, PartyMembershipNotice,
        encode_party_membership_notice,
    };
    use oteryn_protocol_oteryn::zones_nologout::{ServerMessage, encode_server_message};
    assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1));
    const WITH: &[u32] = &[42, 92, 576];
    const WITHOUT: &[u32] = &[42, 92];
    for (advertised, selected) in [(WITH, WITH), (WITHOUT, WITHOUT), (WITH, WITHOUT)] {
        block_on(async {
            let (client, mut server) = tokio::io::duplex(64 * 1024);
            let peer = tokio::spawn(async move {
                join_peer_with(&mut server, advertised, selected, &[],
                    (SNAPSHOT_TYPE_WORLD_SPATIAL_V1, spatial(0)), &[(57, 0, 1, vec![8, 1])]).await
            });
            let mut session = Session::admit(client, admission_with(advertised)?).await?;
            peer.await??;
            let payload = |base, new, kind, bytes: &[u8]| -> Result<Vec<u8>, BoxError> {
                let frame = encode_state_delta(1, 41, 57, base, new, kind, bytes)?;
                Ok(decode_wire_envelope(&frame)?.payload().to_vec())
            };
            let joined = PartyMembershipNotice { member_handle: 7, change: PartyMembershipChange::Joined };
            let notice = encode_party_membership_notice(joined).map_err(|error| format!("{error:?}"))?;
            let revision = |session: &Session<_>| {
                session.gated_revisions.iter().find(|(id, _)| *id == 57).map(|(_, revision)| *revision)
            };
            if selected == WITHOUT {
                assert!(matches!(session.apply_state_delta(41, &payload(0, 1, 2, &notice)?),
                    Err(SessionError::CapabilityNotSelected { capability: 576 })));
                assert_eq!(revision(&session), Some(0));
                return Ok::<(), BoxError>(());
            }
            // A change the client does not know (3) and a truncated notice are clean refusals.
            for malformed in [vec![8, 7, 16, 3], vec![8, 7]] {
                assert!(matches!(session.apply_state_delta(41, &payload(0, 1, 2, &malformed)?),
                    Err(SessionError::Protocol(FoundationProtocolError::MalformedFrame))));
            }
            assert!(matches!(session.apply_state_delta(41, &payload(0, 1, 3, &notice)?),
                Err(SessionError::UnregisteredDeltaType { domain_id: 57, delta_type: 3 })));
            assert!(session.apply_state_delta(41, &payload(1, 2, 2, &notice)?).is_err());
            assert_eq!(revision(&session), Some(0));
            let event = session.apply_state_delta(41, &payload(0, 1, 2, &notice)?)?;
            assert!(matches!(&event, SessionEvent::PartyMembershipNotice(delta)
                if delta.new_revision == 1 && delta.value == joined));
            assert_eq!(event.domain_id(), 57);
            // The server's next message of either type continues the shared revision.
            let status = encode_server_message(&ServerMessage::StatusText("Status".into()))
                .map_err(|error| format!("{error:?}"))?;
            assert!(matches!(session.apply_state_delta(42, &payload(1, 2, 1, &status)?)?,
                SessionEvent::ServerMessage(delta) if delta.base_revision == 1));
            let left = encode_party_membership_notice(PartyMembershipNotice {
                member_handle: 7, change: PartyMembershipChange::Left,
            }).map_err(|error| format!("{error:?}"))?;
            assert!(matches!(session.apply_state_delta(43, &payload(2, 3, 2, &left)?)?,
                SessionEvent::PartyMembershipNotice(delta)
                    if delta.value.change == PartyMembershipChange::Left));
            assert_eq!(revision(&session), Some(3));
            Ok(())
        })??;
    }
    Ok(())
}

#[test]
fn party_membership_notices_share_the_domain_57_revision_only_when_selected() -> Result<(), BoxError> {
    use oteryn_protocol_oteryn::party::{
        CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1, PartyMembershipChange, PartyMembershipNotice,
        encode_party_membership_notice,
    };
    use oteryn_protocol_oteryn::zones_nologout::{ServerMessage, encode_server_message};
    assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1));
    const WITH: &[u32] = &[42, 92, 576];
    const WITHOUT: &[u32] = &[42, 92];
    for (advertised, selected) in [(WITH, WITH), (WITHOUT, WITHOUT), (WITH, WITHOUT)] {
        block_on(async {
            let (client, mut server) = tokio::io::duplex(64 * 1024);
            let peer = tokio::spawn(async move {
                join_peer_with(&mut server, advertised, selected, &[],
                    (SNAPSHOT_TYPE_WORLD_SPATIAL_V1, spatial(0)), &[(57, 0, 1, vec![8, 1])]).await
            });
            let mut session = Session::admit(client, admission_with(advertised)?).await?;
            peer.await??;
            let payload = |base, new, kind, bytes: &[u8]| -> Result<Vec<u8>, BoxError> {
                let frame = encode_state_delta(1, 41, 57, base, new, kind, bytes)?;
                Ok(decode_wire_envelope(&frame)?.payload().to_vec())
            };
            let joined = PartyMembershipNotice { member_handle: 7, change: PartyMembershipChange::Joined };
            let notice = encode_party_membership_notice(joined).map_err(|error| format!("{error:?}"))?;
            let revision = |session: &Session<_>| {
                session.gated_revisions.iter().find(|(id, _)| *id == 57).map(|(_, revision)| *revision)
            };
            if selected == WITHOUT {
                assert!(matches!(session.apply_state_delta(41, &payload(0, 1, 2, &notice)?),
                    Err(SessionError::CapabilityNotSelected { capability: 576 })));
                assert_eq!(revision(&session), Some(0));
                return Ok::<(), BoxError>(());
            }
            // A change the client does not know (5) and a truncated notice are clean refusals.
            for malformed in [vec![8, 7, 16, 5], vec![8, 7]] {
                assert!(matches!(session.apply_state_delta(41, &payload(0, 1, 2, &malformed)?),
                    Err(SessionError::Protocol(FoundationProtocolError::MalformedFrame))));
            }
            assert!(matches!(session.apply_state_delta(41, &payload(0, 1, 3, &notice)?),
                Err(SessionError::UnregisteredDeltaType { domain_id: 57, delta_type: 3 })));
            assert!(session.apply_state_delta(41, &payload(1, 2, 2, &notice)?).is_err());
            assert_eq!(revision(&session), Some(0));
            let event = session.apply_state_delta(41, &payload(0, 1, 2, &notice)?)?;
            assert!(matches!(&event, SessionEvent::PartyMembershipNotice(delta)
                if delta.new_revision == 1 && delta.value == joined));
            assert_eq!(event.domain_id(), 57);
            // The server's next message of either type continues the shared revision.
            let status = encode_server_message(&ServerMessage::StatusText("Status".into()))
                .map_err(|error| format!("{error:?}"))?;
            assert!(matches!(session.apply_state_delta(42, &payload(1, 2, 1, &status)?)?,
                SessionEvent::ServerMessage(delta) if delta.base_revision == 1));
            let left = encode_party_membership_notice(PartyMembershipNotice {
                member_handle: 7, change: PartyMembershipChange::Left,
            }).map_err(|error| format!("{error:?}"))?;
            assert!(matches!(session.apply_state_delta(43, &payload(2, 3, 2, &left)?)?,
                SessionEvent::PartyMembershipNotice(delta)
                    if delta.value.change == PartyMembershipChange::Left));
            for (base, wire_change, change) in [
                (3, 3, PartyMembershipChange::Invited),
                (4, 4, PartyMembershipChange::Disbanded),
            ] {
                let sequence = 41 + base;
                let event = session.apply_state_delta(sequence, &payload(base, base + 1, 2, &[8, 7, 16, wire_change])?)?;
                assert!(matches!(&event, SessionEvent::PartyMembershipNotice(delta)
                    if delta.server_sequence == sequence && delta.base_revision == base
                    && delta.new_revision == base + 1
                    && delta.value == PartyMembershipNotice { member_handle: 7, change }));
                assert_eq!(event.domain_id(), 57);
            }
            assert_eq!(revision(&session), Some(5));
            Ok(())
        })??;
    }
    Ok(())
}
