use oteryn_protocol_oteryn::charm::{
    COMMAND_TYPE_CHARM_ASSIGN_INTENT, STATE_DOMAIN_CHARACTER_CHARMS,
};

#[test]
fn prey_native_capability_routes_tier_and_confirmed_pick_and_refuses_without_selection()
-> Result<(), BoxError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                for selected in [false, true] {
                    let (client, mut server) = tokio::io::duplex(128 * 1024);
                    let requests = [
                        prey::Request::SetTier { slot: 1, tier: 3 },
                        prey::Request::OfferedToday {
                            slot: 1,
                            after: String::new(),
                        },
                        prey::Request::PickAgain {
                            slot: 1,
                            creature: "oteryn:creature.dragon".into(),
                            expected_price_gold: 45000,
                        },
                    ];
                    let expected = requests.clone();
                    let peer = tokio::spawn(async move {
                        join_peer_with(
                            &mut server,
                            CLIENT_SUPPORTED_CAPABILITIES,
                            if selected { &[140] } else { &[] },
                            &[],
                            (1, spatial(0)),
                            &[],
                        )
                        .await?;
                        if selected {
                            for (index, expected) in expected.into_iter().enumerate() {
                                let frame = read_frame(&mut server).await?;
                                let envelope = decode_wire_envelope(&frame)?;
                                let command = envelope.client_command(1)?;
                                let id = 7 + index as u64;
                                assert_eq!((command.command_type, command.command_id), (160, id));
                                assert_eq!(
                                    prey::decode_request(command.payload).map_err(|_| "request")?,
                                    expected
                                );
                                let reply = prey::Reply {
                                    status: 0,
                                    wildcard_balance: 10,
                                    slots: Vec::new(),
                                    list_size: 12,
                                    expansion_owned: true,
                                    offered_today: vec![prey::OfferedCreature {
                                        creature: "oteryn:creature.dragon".into(),
                                        price_gold: 45000,
                                        occupied_slot: 0,
                                    }],
                                    offered_next: String::new(),
                                };
                                let payload = prey::encode_reply(&reply).map_err(|_| "reply")?;
                                write_frame(
                                    &mut server,
                                    &encode_command_result(
                                        1,
                                        34 + id,
                                        id,
                                        CommandStatus::Accepted,
                                        &payload,
                                    )?,
                                )
                                .await?;
                            }
                        }
                        Ok::<(), BoxError>(())
                    });
                    let mut admission = admission()?;
                    admission.supported_capabilities = CLIENT_SUPPORTED_CAPABILITIES;
                    let mut session = Session::admit(client, admission).await?;
                    for request in requests {
                        let payload = prey::encode_request(&request).map_err(|_| "request")?;
                        let result = session.gated_command(140, 160, &payload).await;
                        if selected {
                            let reply =
                                prey::decode_reply(&result?.payload).map_err(|_| "reply")?;
                            assert_eq!(reply.list_size, 12);
                            assert_eq!(reply.offered_today[0].price_gold, 45000);
                        } else {
                            assert!(matches!(
                                result,
                                Err(SessionError::CapabilityNotSelected { capability: 140 })
                            ));
                        }
                    }
                    peer.await??;
                }
                Ok::<(), BoxError>(())
            })?
        })?
        .join()
        .map_err(|_| "Prey selection thread panicked")?
}

#[path = "session_tests_capabilities/forge_world_open_tests.rs"]
mod forge_world_open_tests;

#[path = "session_tests_capabilities/gated_routes.rs"]
mod gated_route_tests;

#[test]
fn console_query_uses_selected_chat_capability_and_leaves_legacy_lines_unchanged()
-> Result<(), BoxError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                use oteryn_protocol_oteryn::chat::console;
                for selected in [false, true] {
                    let (client, mut server) = tokio::io::duplex(128 * 1024);
                    let peer = tokio::spawn(async move {
                        let raw = if selected {
                            vec![(
                                12,
                                0,
                                1,
                                oteryn_protocol_oteryn::chat::encode_chat_rooms(
                                    ChatRoomSet::default(),
                                ),
                            )]
                        } else {
                            vec![]
                        };
                        join_peer_with(
                            &mut server,
                            CLIENT_SUPPORTED_CAPABILITIES,
                            if selected { &[7] } else { &[] },
                            &[],
                            (1, spatial(0)),
                            &raw,
                        )
                        .await?;
                        if selected {
                            let frame = read_frame(&mut server).await?;
                            let envelope = decode_wire_envelope(&frame)?;
                            let command = envelope.client_command(1)?;
                            assert_eq!(command.command_type, console::COMMAND);
                            assert_eq!(
                                console::decode_names(command.payload),
                                Some(vec!["Bryn".into()])
                            );
                            let payload = console::encode_levels(&[Some(42)]).ok_or("levels")?;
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
                        }
                        Ok::<(), BoxError>(())
                    });
                    let mut admission = admission()?;
                    admission.supported_capabilities = CLIENT_SUPPORTED_CAPABILITIES;
                    let mut session = Session::admit(client, admission).await?;
                    let payload = console::encode_names(&["Bryn".into()]).ok_or("names")?;
                    let result = session.gated_command(7, 6117, &payload).await;
                    if selected {
                        assert_eq!(
                            console::decode_levels(&result?.payload),
                            Some(vec![Some(42)])
                        );
                    } else {
                        assert!(matches!(
                            result,
                            Err(SessionError::CapabilityNotSelected { capability: 7 })
                        ));
                    }
                    peer.await??;
                }
                Ok::<(), BoxError>(())
            })
        })?
        .join()
        .map_err(|_| "console session scenario panicked")??
}

#[test]
fn t114_soulseal_command_crosses_selected_session_gate_and_refuses_unselected()
-> Result<(), BoxError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                use oteryn_protocol_oteryn::task_board::soulpit as wire;
                for selected in [false, true] {
                    let (client, mut server) = tokio::io::duplex(128 * 1024);
                    let peer = tokio::spawn(async move {
                        join_peer_with(
                            &mut server,
                            CLIENT_SUPPORTED_CAPABILITIES,
                            if selected { &[72] } else { &[] },
                            &[],
                            (1, spatial(0)),
                            &[],
                        )
                        .await?;
                        if selected {
                            let frame = read_frame(&mut server).await?;
                            let envelope = decode_wire_envelope(&frame)?;
                            let command = envelope.client_command(1)?;
                            assert_eq!(
                                (command.command_type, command.command_id),
                                (wire::COMMAND_TYPE, 7)
                            );
                            assert_eq!(
                                wire::Request::decode(command.payload).map_err(|_| "request")?,
                                wire::Request::Catalogue { after: 0 }
                            );
                            let reply = wire::Reply {
                                status: wire::Status::Refused,
                                balance: None,
                                authorization: None,
                                next: None,
                                total: 0,
                                entries: vec![],
                                rules: wire::EntryRules {
                                    required_level: 8,
                                    time_limit_seconds: 600,
                                    authorization_ms: 10000,
                                },
                                reason: "Stand at the Soulpit entrance".into(),
                            };
                            write_frame(
                                &mut server,
                                &encode_command_result(
                                    1,
                                    41,
                                    7,
                                    CommandStatus::Accepted,
                                    &reply.encode().map_err(|_| "reply")?,
                                )?,
                            )
                            .await?;
                        }
                        Ok::<(), BoxError>(())
                    });
                    let mut admission = admission()?;
                    admission.supported_capabilities = CLIENT_SUPPORTED_CAPABILITIES;
                    let mut session = Session::admit(client, admission).await?;
                    let payload = wire::Request::Catalogue { after: 0 }
                        .encode()
                        .map_err(|_| "payload")?;
                    let result = session
                        .gated_command(72, wire::COMMAND_TYPE, &payload)
                        .await;
                    if selected {
                        assert_eq!(
                            wire::Reply::decode(&result?.payload)
                                .map_err(|_| "reply")?
                                .status,
                            wire::Status::Refused
                        );
                    } else {
                        assert!(matches!(
                            result,
                            Err(SessionError::CapabilityNotSelected { capability: 72 })
                        ));
                    }
                    peer.await??;
                }
                Ok::<(), BoxError>(())
            })?
        })?
        .join()
        .map_err(|_| "Soulseal session test thread failed")?
}

include!("session_tests_coin_history.rs");

/// One container sort exchange whose refusal carries `reply`; reports the result and usability.
async fn refused_sort(
    selected: &'static [u32],
    reply: &'static [u8],
) -> Result<(Result<GatedCommandResult, SessionError>, bool), BoxError> {
    let (client, mut server) = tokio::io::duplex(128 * 1024);
    let peer = tokio::spawn(async move {
        let raw = vec![(
            14,
            1,
            1,
            oteryn_protocol_oteryn::container_tree::encode_container_views(&Default::default())
                .map_err(|e| format!("{e:?}"))?,
        )];
        join_peer_with(
            &mut server,
            CLIENT_SUPPORTED_CAPABILITIES,
            selected,
            &[],
            item_snapshot(vec![])?,
            &raw,
        )
        .await?;
        let frame = read_frame(&mut server).await?;
        let command = decode_wire_envelope(&frame)?.client_command(1)?;
        write_frame(
            &mut server,
            &encode_command_result(1, 41, command.command_id, CommandStatus::Rejected, reply)?,
        )
        .await?;
        Ok::<(), BoxError>(())
    });
    let mut admission = admission()?;
    admission.supported_capabilities = CLIENT_SUPPORTED_CAPABILITIES;
    let mut session = Session::admit(client, admission).await?;
    let result = session.gated_command(146, 168, &[3, 1, 0, 0]).await;
    peer.await??;
    Ok((result, session.is_usable()))
}

#[test]
fn gated_refusal_detail_must_match_the_negotiated_carrier() -> Result<(), BoxError> {
    const LEGACY: &[u32] = &[4, 6, 12, 14, 66, 146];
    const NATIVE: &[u32] = &[4, 6, 12, 14, 66, 146, 744];
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                // Without 744 a native detail (26, InvalidCursor) was never negotiated.
                let (result, usable) = refused_sort(LEGACY, &[0x78, 0x1a]).await?;
                assert!(result.is_err() && !usable, "{result:?}");
                // With 744 an unknown detail is malformed.
                let (result, usable) = refused_sort(NATIVE, &[0x78, 0x7f]).await?;
                assert!(result.is_err() && !usable, "{result:?}");
                // A negotiated detail and an empty refusal reach the panel.
                let (result, usable) = refused_sort(NATIVE, &[0x78, 0x1a]).await?;
                assert_eq!(result?.payload, [0x78, 0x1a]);
                assert!(usable);
                let (result, usable) = refused_sort(LEGACY, &[]).await?;
                assert_eq!(result?.status, CommandStatus::Rejected);
                assert!(usable);
                Ok::<(), BoxError>(())
            })?
        })?
        .join()
        .map_err(|_| "refusal detail thread panicked")?
}

#[test]
fn gated_sort_rejects_a_legacy_code_without_the_command_carrier() -> Result<(), BoxError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                let (result, usable) = refused_sort(&[4, 6, 12, 14, 66, 146], &[0x78, 0x01]).await?;
                assert!(result.is_err() && !usable, "{result:?}");
                let (result, usable) = refused_sort(&[4, 6, 12, 14, 66, 146, 744], &[0x78, 0x01]).await?;
                assert_eq!(result?.payload, [0x78, 0x01]);
                assert!(usable);
                Ok::<(), BoxError>(())
            })?
        })?
        .join()
        .map_err(|_| "sort refusal carrier thread panicked")?
}

async fn context_use_reply(
    status: CommandStatus,
    reply: Vec<u8>,
) -> Result<(Result<GatedCommandResult, SessionError>, bool), BoxError> {
    let (client, mut server) = tokio::io::duplex(128 * 1024);
    let peer = tokio::spawn(async move {
        let raw = vec![(
            14,
            1,
            1,
            oteryn_protocol_oteryn::container_tree::encode_container_views(&Default::default())
                .map_err(|e| format!("{e:?}"))?,
        )];
        join_peer_with(
            &mut server,
            CLIENT_SUPPORTED_CAPABILITIES,
            &[4, 6, 12, 14],
            &[],
            item_snapshot(vec![])?,
            &raw,
        )
        .await?;
        let frame = read_frame(&mut server).await?;
        let command = decode_wire_envelope(&frame)?.client_command(1)?;
        write_frame(
            &mut server,
            &encode_command_result(1, 41, command.command_id, status, &reply)?,
        )
        .await?;
        Ok::<(), BoxError>(())
    });
    let mut admission = admission()?;
    admission.supported_capabilities = CLIENT_SUPPORTED_CAPABILITIES;
    let mut session = Session::admit(client, admission).await?;
    let result = session
        .world_context_use(
            &oteryn_protocol_oteryn::world_object::encode_use_item_intent(ItemHandle::MIN),
        )
        .await;
    peer.await??;
    Ok((result, session.is_usable()))
}

#[test]
fn context_use_result_must_decode() -> Result<(), BoxError> {
    use oteryn_protocol_oteryn::world_object::{UseDisposition, encode_use_result};
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                for status in [CommandStatus::Accepted, CommandStatus::Rejected] {
                    let (result, usable) = context_use_reply(status, vec![0xff]).await?;
                    assert!(result.is_err() && !usable, "{result:?}");
                }
                let valid =
                    encode_use_result(UseDisposition::Committed).map_err(|e| format!("{e:?}"))?;
                let (result, usable) =
                    context_use_reply(CommandStatus::Accepted, valid.clone()).await?;
                assert_eq!(result?.payload, valid);
                assert!(usable);
                let (result, usable) = context_use_reply(CommandStatus::Rejected, vec![]).await?;
                assert_eq!(result?.status, CommandStatus::Rejected);
                assert!(usable);
                Ok::<(), BoxError>(())
            })?
        })?
        .join()
        .map_err(|_| "context use thread panicked")?
}

#[test]
fn container_sort_native_admission_emits_selected_sort_command() -> Result<(), BoxError> {
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        block_on(async {
            for selected in [false, true] {
                let (client, mut server) = tokio::io::duplex(128 * 1024);
                let peer = tokio::spawn(async move {
                    let raw = if selected { vec![(14, 1, 1, oteryn_protocol_oteryn::container_tree::encode_container_views(&Default::default()).map_err(|e| format!("{e:?}"))?)] } else { vec![] };
                    join_peer_with(&mut server, CLIENT_SUPPORTED_CAPABILITIES,
                        if selected { &[4, 6, 12, 14, 146] } else { &[] }, &[],
                        if selected { item_snapshot(vec![])? } else { (1, spatial(0)) },
                        &raw).await?;
                    if selected {
                        let frame = read_frame(&mut server).await?;
                        let envelope = decode_wire_envelope(&frame)?;
                        let command = envelope.client_command(1)?;
                        assert_eq!(command.command_type, 168);
                        assert_eq!(command.payload, [3, 1, 0, 0]);
                        write_frame(&mut server, &encode_command_result(1, 41,
                            command.command_id, CommandStatus::Accepted, &[1])?).await?;
                    }
                    Ok::<(), BoxError>(())
                });
                let mut admission = admission()?;
                admission.supported_capabilities = CLIENT_SUPPORTED_CAPABILITIES;
                let mut session = Session::admit(client, admission).await?;
                let result = session.gated_command(146, 168, &[3, 1, 0, 0]).await;
                if selected { assert_eq!(result?.payload, [1]); }
                else { assert!(matches!(result, Err(SessionError::CapabilityNotSelected { capability: 146 }))); }
                peer.await??;
            }
            Ok::<(), BoxError>(())
        })?
    })?.join().map_err(|_| "container sort thread panicked")?
}
