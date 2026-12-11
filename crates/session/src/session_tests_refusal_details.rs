// Production session decode, including capability negotiation and the next-result reset.
#[test]
fn refusal_details_survive_step_and_use_exchange() -> Result<(), BoxError> {
    std::thread::Builder::new().stack_size(64 << 20).spawn(||block_on(async {
        let selected: &[u32] = &[66];
        let (client, mut server)=tokio::io::duplex(65536);
        let peer=tokio::spawn(async move {
            join_peer(&mut server,selected,selected,&[]).await?;
            for (sequence, use_result) in [(41,false),(42,true),(43,false)] {
                let bytes=read_frame(&mut server).await?;
                let envelope=decode_wire_envelope(&bytes)?;
                let command=envelope.client_command(1)?;
                let mut payload=if use_result {world_object::encode_use_result(UseDisposition::TooFar).map_err(|e|format!("{e:?}"))?} else {encode_step_result(StepDisposition::Blocked)};
                if sequence!=43 {oteryn_protocol_oteryn::refusal_detail::append_refusal_detail(&mut payload,selected,Some(oteryn_protocol_oteryn::refusal_detail::RefusalDetail::TooFarAway));}
                write_frame(&mut server,&encode_command_result(1,sequence,command.command_id,CommandStatus::Accepted,&payload)?).await?;
            }
            Ok::<(),BoxError>(())
        });
        let mut session=Session::admit(client,admission_with(selected)?).await?;
        session.step(StepDirection::North).await?;
        assert_eq!(session.last_refusal_detail(),Some(oteryn_protocol_oteryn::refusal_detail::RefusalDetail::TooFarAway));
        session.use_object(b"door",2).await?;
        assert_eq!(session.last_refusal_detail().map(|d|d.reference_message()),Some("Too far away."));
        session.step(StepDirection::North).await?;
        assert_eq!(session.last_refusal_detail(),None);
        peer.await??;
        Ok(())
    }))?.join().map_err(|_|"refusal-details test panicked")??
}

#[test]
fn command_refusal_detail_is_decoded_only_for_negotiated_use_refusals() -> Result<(), BoxError> {
    use refusal_detail::{
        CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail,
    };
    const SELECTED: &[u32] = &[
        CAPABILITY_REFUSAL_DETAIL_V1,
        CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
    ];
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                for (capabilities, disposition, status, allowed) in [
                    (
                        SELECTED,
                        UseDisposition::Rejected,
                        CommandStatus::Rejected,
                        true,
                    ),
                    (
                        &SELECTED[..1],
                        UseDisposition::Rejected,
                        CommandStatus::Rejected,
                        false,
                    ),
                    (
                        SELECTED,
                        UseDisposition::Committed,
                        CommandStatus::Accepted,
                        false,
                    ),
                ] {
                    let (client, mut server) = tokio::io::duplex(65536);
                    let peer = tokio::spawn(async move {
                        join_peer(&mut server, capabilities, capabilities, &[]).await?;
                        let request = read_frame(&mut server).await?;
                        let command = decode_wire_envelope(&request)?.client_command(1)?;
                        assert_eq!(command.command_type, world_object::COMMAND_TYPE_USE_INTENT);
                        let payload = [8, disposition as u8, 120, RefusalDetail::Busy as u8];
                        write_frame(
                            &mut server,
                            &encode_command_result(1, 41, command.command_id, status, &payload)?,
                        )
                        .await?;
                        Ok::<(), BoxError>(())
                    });
                    let mut session = Session::admit(client, admission_with(capabilities)?).await?;
                    let outcome = session.use_object(b"door", 2).await;
                    if allowed {
                        assert_eq!(outcome?.disposition, disposition);
                        assert_eq!(session.last_refusal_detail(), Some(RefusalDetail::Busy));
                    } else {
                        assert!(outcome.is_err());
                        assert_eq!(session.last_refusal_detail(), None);
                    }
                    peer.await??;
                }
                Ok(())
            })
        })?
        .join()
        .map_err(|_| "command refusal detail test panicked")??
}

#[test]
fn refusal_suffix_requires_selection_and_rejects_unknown_or_success_detail() -> Result<(), BoxError>
{
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                let cases: [(&'static [u32], bool, u8); 3] =
                    [(&[], false, 2), (&[66], false, 9), (&[66], true, 2)];
                for (selected, moved, detail) in cases {
                    let (client, mut server) = tokio::io::duplex(65536);
                    let peer = tokio::spawn(async move {
                        join_peer(&mut server, selected, selected, &[]).await?;
                        let wire = read_frame(&mut server).await?;
                        let envelope = decode_wire_envelope(&wire)?;
                        let command = envelope.client_command(1)?;
                        let mut payload = encode_step_result(if moved {
                            StepDisposition::Moved
                        } else {
                            StepDisposition::Blocked
                        });
                        payload.extend([120, detail]);
                        write_frame(
                            &mut server,
                            &encode_command_result(
                                1,
                                41,
                                command.command_id,
                                CommandStatus::Accepted,
                                &payload,
                            )?,
                        )
                        .await?;
                        Ok::<(), BoxError>(())
                    });
                    let mut session = Session::admit(client, admission_with(selected)?).await?;
                    let result = session.step(StepDirection::North).await;
                    if selected.is_empty() {
                        assert!(matches!(result, Err(SessionError::WorldSpatial(_))));
                    } else if detail == 9 {
                        assert!(matches!(result, Err(SessionError::ItemView(_))));
                    } else {
                        assert!(matches!(result, Err(SessionError::SessionUnusable)));
                    }
                    assert_eq!(session.last_refusal_detail(), None);
                    peer.await??;
                }
                Ok(())
            })
        })?
        .join()
        .map_err(|_| "refusal suffix test panicked")??
}

#[test]
fn house_detail_requires_a_canonical_command_nine_suffix() -> Result<(), BoxError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                const SELECTED: &[u32] = &[4, 6, 12, 14, 66, 740];
                for (payload, allowed) in [
                    (&[8, 9, 120, 9][..], true),
                    (&[8, 9, 120, 137, 128, 128, 0][..], false),
                ] {
                    let (client, mut server) = tokio::io::duplex(65536);
                    let peer = tokio::spawn(async move {
                        join_peer_with(
                            &mut server,
                            SELECTED,
                            SELECTED,
                            &[],
                            item_snapshot(vec![])?,
                            &[
                                inventory_domain(1, &CharacterInventory::default())?,
                                (14, 1, 1, vec![]),
                            ],
                        )
                        .await?;
                        let frame = read_frame(&mut server).await?;
                        let envelope = decode_wire_envelope(&frame)?;
                        let command = envelope.client_command(1)?;
                        assert_eq!(command.command_type, COMMAND_TYPE_ITEM_MOVE_INTENT);
                        write_frame(
                            &mut server,
                            &encode_command_result(
                                1, 41, command.command_id, CommandStatus::Accepted, payload,
                            )?,
                        )
                        .await?;
                        Ok::<(), BoxError>(())
                    });
                    let mut session = Session::admit(client, admission_with(SELECTED)?).await?;
                    let response = session.move_item_counted(item_movement::MoveRequest {
                        source: handle(2),
                        destination: ItemMoveDestination::MainBackpack,
                        count: None,
                    }).await;
                    if allowed {
                        assert_eq!(
                            response?.detail,
                            Some(refusal_detail::RefusalDetail::HouseItemMoveDenied)
                        );
                    } else {
                        assert!(matches!(response, Err(SessionError::ItemView(_))));
                    }
                    peer.await??;
                }
                Ok(())
            })
        })?
        .join()
        .map_err(|_| "House move suffix test panicked")??
}

#[test]
fn hotkey_refusal_detail_preserves_session() -> Result<(), BoxError> {
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| block_on(async {
        let selected: &[u32] = &[4, 6, 12, 14, 66, 179];
        let (client, mut server) = tokio::io::duplex(65536);
        let peer = tokio::spawn(async move {
            join_peer_with(&mut server, CLIENT_SUPPORTED_CAPABILITIES, selected, &[], item_snapshot(vec![])?, &[(9, 1, 1, item_view::encode_character_inventory_with_equip_drop(&CharacterInventory::default(), true).map_err(|e| format!("{e:?}"))?), (14, 1, 1, vec![])]).await?;
            for sequence in [41, 42] {
                let bytes = read_frame(&mut server).await?;
                let envelope = decode_wire_envelope(&bytes)?;
                let command = envelope.client_command(1)?;
                let mut payload = vec![8, 5];
                refusal_detail::append_refusal_detail(&mut payload, selected, Some(refusal_detail::RefusalDetail::NotEnoughRoom));
                write_frame(&mut server, &encode_command_result(1, sequence, command.command_id, CommandStatus::Accepted, &payload)?).await?;
            }
            Ok::<(), BoxError>(())
        });
        let mut admission = item_admission()?;
        admission.supported_capabilities = CLIENT_SUPPORTED_CAPABILITIES;
        let mut session = Session::admit(client, admission).await?;
        for _ in 0..2 {
            let result = session.equip_item_definition(std::num::NonZeroU32::MIN).await?;
            assert_eq!(result.outcome, ItemMoveOutcome::NoRoom);
            assert_eq!(session.last_refusal_detail(), Some(refusal_detail::RefusalDetail::NotEnoughRoom));
        }
        peer.await??;
        Ok(())
    }))?.join().map_err(|_| "hotkey refusal test panicked")??
}

#[test]
fn admission_bounds_backpressured_bootstrap() -> Result<(), BoxError> {
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| block_on(async {
        let (client, _server) = tokio::io::duplex(1);
        let mut admission = admission_with(&[])?;
        admission.deadline = Duration::from_millis(10);
        let result = tokio::time::timeout(Duration::from_secs(1), Session::admit(client, admission)).await;
        assert!(matches!(result, Ok(Err(SessionError::Timeout(_)))));
        Ok(())
    }))?.join().map_err(|_| "bootstrap deadline test panicked")??
}
