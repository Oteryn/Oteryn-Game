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
fn leader_monster_killed_requires_selected_capability() -> Result<(), BoxError> {
    use oteryn_protocol_oteryn::zones_nologout::{
        CAPABILITY_LEADER_MONSTER_KILLED_V1, CAPABILITY_ZONES_NOLOGOUT_V1, ServerMessage,
    };
    const WITH: &[u32] = &[
        CAPABILITY_ZONES_NOLOGOUT_V1,
        CAPABILITY_LEADER_MONSTER_KILLED_V1,
    ];
    const WITHOUT: &[u32] = &[CAPABILITY_ZONES_NOLOGOUT_V1];
    assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&CAPABILITY_LEADER_MONSTER_KILLED_V1));
    block_on(async {
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let peer = tokio::spawn(async move {
            join_peer_with(
                &mut server,
                WITH,
                WITHOUT,
                &[],
                (SNAPSHOT_TYPE_WORLD_SPATIAL_V1, spatial(0)),
                &[(57, 0, 1, vec![8, 1])],
            )
            .await
        });
        let mut session = Session::admit(client, admission_with(WITH)?).await?;
        peer.await??;
        let banner = b"\x3a\x17\x0a\x13oteryn:creature.rat\x10\x02";
        let frame = encode_state_delta(1, 41, 57, 0, 1, 1, banner)?;
        let event = session.apply_state_delta(41, decode_wire_envelope(&frame)?.payload());
        assert!(
            matches!(
                event,
                Err(SessionError::CapabilityNotSelected { capability: 748 })
            ),
            "{event:?}"
        );
        assert_eq!(
            session
                .gated_revisions
                .iter()
                .find(|(id, _)| *id == 57)
                .map(|(_, revision)| *revision),
            Some(0)
        );

        let previous = session.disconnect();
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let peer = tokio::spawn(async move {
            let request = read_frame(&mut server).await?;
            let envelope = decode_wire_envelope(&request)?;
            let resume = envelope.client_resume()?;
            assert_eq!(resume.supported_capabilities, WITHOUT);
            let frame = oteryn_protocol_oteryn::encode_server_resume_accepted(
                &oteryn_protocol_oteryn::ServerResumeAcceptedValue {
                    game_session_id: resume.game_session_id,
                    connection_generation: 2,
                    current_server_sequence: 41,
                    next_command_id: 7,
                    schema_revision: 1,
                    selected_capabilities: WITH,
                },
            )?;
            write_frame(&mut server, &frame).await?;
            Ok::<(), BoxError>(())
        });
        let resumed = Session::resume(
            client,
            previous,
            Recovery {
                reconnect_material: b"recovery",
                schema_revision: 1,
                client_build_id: "recovery-test",
                deadline: DEADLINE,
                appearance_items: None,
            },
        )
        .await;
        peer.await??;
        assert!(matches!(resumed, Err(SessionError::ResumeSelectionChanged)));

        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let peer = tokio::spawn(async move {
            join_peer_with(
                &mut server,
                WITH,
                WITH,
                &[],
                (SNAPSHOT_TYPE_WORLD_SPATIAL_V1, spatial(0)),
                &[(57, 0, 1, vec![8, 1])],
            )
            .await
        });
        let mut session = Session::admit(client, admission_with(WITH)?).await?;
        peer.await??;
        assert!(matches!(
            session.apply_state_delta(41, decode_wire_envelope(&frame)?.payload())?,
            SessionEvent::ServerMessage(delta)
                if delta.new_revision == 1 && delta.value == ServerMessage::LeaderMonsterKilled {
                    creature: "oteryn:creature.rat".into(), charm_points: 2,
                }
        ));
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
    assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&754));
    const WITH: &[u32] = &[42, 92, 576];
    const WITH_V2: &[u32] = &[42, 92, 576, 754];
    const WITHOUT: &[u32] = &[42, 92];
    for (advertised, selected) in
        [(WITH, WITH), (WITH_V2, WITH_V2), (WITHOUT, WITHOUT), (WITH, WITHOUT)]
    {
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
            // A change the client does not know and a truncated notice are clean refusals. An
            // invitation (3) or disband (4) is known only with 754.
            let unknown: &[u8] = if selected == WITH_V2 { &[5] } else { &[3, 4, 5] };
            for malformed in unknown.iter().map(|change| vec![8, 7, 16, *change]).chain([vec![8, 7]]) {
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
            if selected == WITH_V2 {
                for (sequence, base, change) in [
                    (44, 3, PartyMembershipChange::Invited),
                    (45, 4, PartyMembershipChange::Disbanded),
                ] {
                    let notice = encode_party_membership_notice(PartyMembershipNotice {
                        member_handle: 7, change,
                    }).map_err(|error| format!("{error:?}"))?;
                    assert!(matches!(
                        session.apply_state_delta(sequence, &payload(base, base + 1, 2, &notice)?)?,
                        SessionEvent::PartyMembershipNotice(delta) if delta.value.change == change));
                }
            }
            Ok(())
        })??;
    }
    Ok(())
}

#[test]
fn raid_subscribe_and_ack_require_the_server_message_stream() -> Result<(), BoxError> {
    use oteryn_protocol_oteryn::raid_schedule::{
        CAPABILITY_RAID_SCHEDULE_V1, COMMAND_TYPE_RAID_NOTICE_ACK, COMMAND_TYPE_RAID_SUBSCRIBE,
    };
    use oteryn_protocol_oteryn::zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1;
    const SUPPORTED: &[u32] = &[CAPABILITY_ZONES_NOLOGOUT_V1, CAPABILITY_RAID_SCHEDULE_V1];
    const SELECTED: &[u32] = &[CAPABILITY_RAID_SCHEDULE_V1];
    block_on(async {
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let peer = tokio::spawn(async move {
            join_peer_with(
                &mut server,
                SUPPORTED,
                SELECTED,
                &[],
                (SNAPSHOT_TYPE_WORLD_SPATIAL_V1, spatial(0)),
                &[],
            )
            .await
        });
        let mut session = Session::admit(client, admission_with(SUPPORTED)?).await?;
        // The peer closes its end after the join: a command that is sent fails on the stream.
        peer.await??;
        for (command_type, payload) in [
            (COMMAND_TYPE_RAID_SUBSCRIBE, &[0_u8][..]),
            (COMMAND_TYPE_RAID_NOTICE_ACK, &7_u64.to_be_bytes()[..]),
        ] {
            let result = session
                .gated_command(CAPABILITY_RAID_SCHEDULE_V1, command_type, payload)
                .await;
            assert!(
                matches!(
                    result,
                    Err(SessionError::CapabilityNotSelected {
                        capability: CAPABILITY_ZONES_NOLOGOUT_V1
                    })
                ),
                "{result:?}"
            );
            assert!(session.is_usable());
        }
        Ok::<(), BoxError>(())
    })?
}
