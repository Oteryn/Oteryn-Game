#[test]
fn p17c_exiva_selection_routes_command_170_and_refuses_without_selection() -> Result<(), BoxError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                for selected in [false, true] {
                    let (client, mut server) = tokio::io::duplex(64 * 1024);
                    let peer = tokio::spawn(async move {
                        join_peer_with(
                            &mut server,
                            CLIENT_SUPPORTED_CAPABILITIES,
                            if selected { &[147] } else { &[] },
                            &[],
                            (1, spatial(0)),
                            &[],
                        )
                        .await?;
                        if selected {
                            for (id, payload, reply) in [
                                (7, vec![6, b'A', b'l'], vec![1]),
                                (8, vec![5], vec![2, 2, 0]),
                            ] {
                                let frame = read_frame(&mut server).await?;
                                let envelope = decode_wire_envelope(&frame)?;
                                let command = envelope.client_command(1)?;
                                assert_eq!(
                                    (command.command_type, command.command_id, command.payload),
                                    (170, id, payload.as_slice())
                                );
                                write_frame(
                                    &mut server,
                                    &encode_command_result(
                                        1,
                                        34 + id,
                                        id,
                                        CommandStatus::Accepted,
                                        &reply,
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
                    let result = session.gated_command(147, 170, &[6, b'A', b'l']).await;
                    if selected {
                        assert_eq!(result?.payload, [1]);
                        let result = session.gated_command(147, 170, &[5]).await?;
                        assert_eq!(
                            exiva::PlayerList::decode(&result.payload)
                                .ok_or("list")?
                                .modes,
                            2
                        );
                    } else {
                        assert!(matches!(
                            result,
                            Err(SessionError::CapabilityNotSelected { capability: 147 })
                        ));
                    }
                    peer.await??;
                }
                Ok::<(), BoxError>(())
            })?
        })?
        .join()
        .map_err(|_| "Exiva selection thread panicked")?
}

#[test]
fn selected_mechanic_panels_have_raw_command_routes() -> Result<(), BoxError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                // The adapters for CLIENT-E2E-1 all call gated_command, including opt-in panels.
                for (capability, command_type) in [
                    (40, 40),
                    (42, 45),
                    (43, 48),
                    (60, 78),
                    (62, 79),
                    (63, 80),
                    (68, 85),
                    (72, 89),
                    (81, 97),
                    (140, 160),
                    (165, 220),
                    // CL25J: include every newly composed feature route.
                    (151, 177),
                    (152, 181),
                    (153, 182),
                    (154, 183),
                    (179, 348),
                    (195, 378),
                    (197, 383),
                    (199, 387),
                    (225, 431),
                    (230, 440),
                ] {
                    assert!(
                        gated_routes().any(|(id, commands, _)| id == capability
                            && commands.contains(&command_type)),
                        "missing panel route for capability {capability}"
                    );
                }
                let (client, mut server) = tokio::io::duplex(64 * 1024);
                let peer = tokio::spawn(async move {
                    join_peer(&mut server, &[40], &[40], &[]).await?;
                    let frame = read_frame(&mut server).await?;
                    assert_eq!(
                        decode_wire_envelope(&frame)?
                            .client_command(1)?
                            .command_type,
                        40
                    );
                    write_frame(
                        &mut server,
                        &encode_command_result(1, 41, 7, CommandStatus::Accepted, b"guild")?,
                    )
                    .await?;
                    Ok::<(), BoxError>(())
                });
                let mut session = Session::admit(client, admission_with(&[40])?).await?;
                assert!(session.is_selected(40));
                assert_eq!(session.gated_command(40, 40, b"").await?.payload, b"guild");
                peer.await??;
                Ok(())
            })?
        })?
        .join()
        .map_err(|_| "panel routes thread panicked")?
}

#[test]
fn npc_service_and_staff_prerequisites_route_with_interleaved_domains() -> Result<(), BoxError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                let npc = EntityRef {
                    identity: [9; 16],
                    generation: 2,
                };
                let conversation = npc_service::NpcConversation {
                    open: Some((npc, npc_service::NpcConversationState::Open)),
                    lines: vec!["Trade?".into()],
                };
                let window = npc_service::NpcTradeWindow {
                    details: Vec::new(),
                    open: Some((npc, 7)),
                    offers: vec![npc_service::NpcOffer {
                        item_definition_ref: 5,
                        side: NpcTradeSide::Buy,
                        count: 1,
                        unit_price: 12,
                    }],
                };
                let expected = window.clone();
                let (client, mut server) = tokio::io::duplex(64 * 1024);
                let peer = tokio::spawn(async move {
                    join_peer_with(
                        &mut server,
                        CLIENT_SUPPORTED_CAPABILITIES,
                        &[3, 51],
                        &[],
                        (1, spatial(0)),
                        &[
                            (
                                7,
                                0,
                                1,
                                npc_service::encode_npc_conversation(&Default::default())
                                    .map_err(|e| format!("conversation: {e:?}"))?,
                            ),
                            (
                                8,
                                0,
                                1,
                                npc_service::encode_npc_trade_window(&Default::default())
                                    .map_err(|e| format!("window: {e:?}"))?,
                            ),
                        ],
                    )
                    .await?;
                    let frame = read_frame(&mut server).await?;
                    let envelope = decode_wire_envelope(&frame)?;
                    let command = envelope.client_command(1)?;
                    assert_eq!(command.command_type, 7);
                    assert_eq!(
                        npc_service::decode_npc_talk_intent(command.payload)
                            .map_err(|e| format!("talk: {e:?}"))?
                            .text,
                        "trade"
                    );
                    write_frame(
                        &mut server,
                        &encode_command_result(
                            1,
                            41,
                            7,
                            CommandStatus::Accepted,
                            &npc_service::encode_npc_intent_result(NpcIntentDisposition::Ok),
                        )?,
                    )
                    .await?;
                    write_frame(
                        &mut server,
                        &encode_state_delta(
                            1,
                            42,
                            7,
                            0,
                            1,
                            1,
                            &npc_service::encode_npc_conversation(&conversation)
                                .map_err(|e| format!("conversation: {e:?}"))?,
                        )?,
                    )
                    .await?;
                    write_frame(
                        &mut server,
                        &encode_state_delta(
                            1,
                            43,
                            8,
                            0,
                            1,
                            1,
                            &npc_service::encode_npc_trade_window(&window)
                                .map_err(|e| format!("window: {e:?}"))?,
                        )?,
                    )
                    .await?;
                    let frame = read_frame(&mut server).await?;
                    let envelope = decode_wire_envelope(&frame)?;
                    let command = envelope.client_command(1)?;
                    assert_eq!(command.command_type, 60);
                    assert_eq!(
                        staff::decode_envelope(command.payload)?.principal,
                        "operator"
                    );
                    let result = staff::StaffResult {
                        code: staff::StaffCode::TierInsufficient,
                        disposition: 2,
                        control_seq: 1,
                        link_sha256: vec![3; 32],
                        mute_until_ms: 0,
                    };
                    write_frame(
                        &mut server,
                        &encode_state_delta(
                            1,
                            44,
                            8,
                            1,
                            2,
                            1,
                            &npc_service::encode_npc_trade_window(&Default::default())
                                .map_err(|e| format!("window: {e:?}"))?,
                        )?,
                    )
                    .await?;
                    write_frame(
                        &mut server,
                        &encode_command_result(
                            1,
                            45,
                            8,
                            CommandStatus::Accepted,
                            &staff::encode_result(&result)?,
                        )?,
                    )
                    .await?;
                    Ok::<(), BoxError>(())
                });
                let mut admission = admission()?;
                admission.supported_capabilities = CLIENT_SUPPORTED_CAPABILITIES;
                let mut session = Session::admit(client, admission).await?;
                assert!(matches!(
                    session.gated_command(81, 97, b"").await,
                    Err(SessionError::CapabilityNotSelected { capability: 81 })
                ));
                let payload = npc_service::encode_npc_talk_intent(&npc_service::NpcTalkIntent {
                    npc_actor: npc,
                    text: "trade".into(),
                })
                .map_err(|e| format!("talk: {e:?}"))?;
                let result = session.gated_command(3, 7, &payload).await?;
                assert_eq!(
                    npc_service::decode_npc_intent_result(&result.payload)
                        .map_err(|e| format!("result: {e:?}"))?,
                    NpcIntentDisposition::Ok
                );
                let delta = session.read_gated_delta(8, 1).await?;
                assert_eq!(
                    npc_service::decode_npc_trade_window(&delta.payload)
                        .map_err(|e| format!("window: {e:?}"))?,
                    expected
                );
                assert!(matches!(
                    session.take_events().as_slice(),
                    [SessionEvent::NpcConversation(_)]
                ));
                let envelope = staff::SignedEnvelope {
                    principal: "operator".into(),
                    canonical: vec![1],
                    signature: vec![2],
                };
                let result = session
                    .gated_command(51, 60, &staff::encode_envelope(&envelope)?)
                    .await?;
                assert_eq!(
                    staff::decode_result(&result.payload)?.code,
                    staff::StaffCode::TierInsufficient
                );
                assert!(matches!(
                    session.take_events().as_slice(),
                    [SessionEvent::NpcTradeWindow(_)]
                ));
                peer.await??;
                Ok::<(), BoxError>(())
            })?
        })?
        .join()
        .map_err(|_| "NPC session thread panicked")?
}

#[test]
fn world_event_query_uses_selected_session_and_empty_payload() -> Result<(), BoxError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&53));
                assert!(gated_routes().any(|(id, commands, _)| id == 53 && commands.contains(&64)));
                let (client, mut server) = tokio::io::duplex(64 * 1024);
                let peer = tokio::spawn(async move {
                    join_peer(&mut server, &[53], &[53], &[]).await?;
                    let frame = read_frame(&mut server).await?;
                    let command = decode_wire_envelope(&frame)?.client_command(1)?;
                    assert_eq!(command.command_type, 64);
                    assert!(command.payload.is_empty());
                    let payload =
                        world_event::encode_world_event_state(&world_event::WorldEventState {
                            reset_epoch: 9,
                            active: true,
                            announcement: "Fair".into(),
                        })
                        .map_err(|_| "world-event encode failed")?;
                    write_frame(
                        &mut server,
                        &encode_command_result(1, 41, 7, CommandStatus::Accepted, &payload)?,
                    )
                    .await?;
                    Ok::<(), BoxError>(())
                });
                let mut session = Session::admit(client, admission_with(&[53])?).await?;
                let result = session.gated_command(53, 64, &[]).await?;
                assert_eq!(
                    world_event::decode_world_event_state(&result.payload)
                        .map_err(|_| "world-event decode failed")?
                        .announcement,
                    "Fair"
                );
                peer.await??;
                Ok(())
            })?
        })?
        .join()
        .map_err(|_| "world-event session test thread panicked")?
}

#[test]
fn highscores_query_uses_selected_session_and_preserves_live_result() -> Result<(), BoxError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&9));
                let world = highscores::WorldId::decode(&[
                    90, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 90,
                ])?;
                for selected in [false, true] {
                    let (client, mut server) = tokio::io::duplex(64 * 1024);
                    let peer = tokio::spawn(async move {
                        let caps: &[u32] = if selected { &[9] } else { &[] };
                        join_peer(&mut server, &[9], caps, &[]).await?;
                        if selected {
                            let frame = read_frame(&mut server).await?;
                            let envelope = decode_wire_envelope(&frame)?;
                            let command = envelope.client_command(1)?;
                            assert_eq!(command.command_type, 14);
                            let query = highscores::decode_highscores_query(command.payload)
                                .map_err(|e| format!("{e:?}"))?;
                            assert_eq!((query.category, query.page, query.snapshot_id), (1, 1, 0));
                            assert_eq!(query.world, Some(world));
                            assert!(query.details);
                            let reply = highscores::HighscoresResult {
                                world: Some(world),
                                total_pages: None,
                                own_page: None,
                                category: 1,
                                snapshot_id: 77,
                                computed_at: 1234,
                                page: 1,
                                has_more: false,
                                rows: vec![],
                                own_row: None,
                            };
                            let payload = highscores::encode_highscores_result(&reply)
                                .map_err(|e| format!("{e:?}"))?;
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
                    let mut session = Session::admit(client, admission_with(&[9])?).await?;
                    let payload =
                        highscores::encode_highscores_query(highscores::HighscoresQuery {
                            world: Some(world),
                            page_count: false,
                            details: true,
                            category: 1,
                            vocation: 0,
                            page: 1,
                            snapshot_id: 0,
                        })
                        .map_err(|e| format!("{e:?}"))?;
                    let result = session.gated_command(9, 14, &payload).await;
                    if selected {
                        let reply = highscores::decode_highscores_result(&result?.payload)
                            .map_err(|e| format!("{e:?}"))?;
                        assert_eq!((reply.snapshot_id, reply.computed_at), (77, 1234));
                        assert_eq!(reply.world, Some(world));
                    } else {
                        assert!(matches!(
                            result,
                            Err(SessionError::CapabilityNotSelected { capability: 9 })
                        ));
                    }
                    peer.await??;
                }
                Ok(())
            })?
        })?
        .join()
        .map_err(|_| "highscores session test panicked")?
}

#[test]
fn highscores_terminal_refusal_requires_an_empty_payload() -> Result<(), BoxError> {
    use oteryn_protocol_oteryn::encode_command_error_result;

    block_on(async {
        for reason in [
            FoundationProtocolError::NotSupported,
            FoundationProtocolError::SnapshotExpired,
        ] {
            for has_payload in [false, true] {
                let (client, mut server) = tokio::io::duplex(64 * 1024);
                let peer = tokio::spawn(async move {
                    join_peer(&mut server, &[9], &[9], &[]).await?;
                    let frame = read_frame(&mut server).await?;
                    let command = decode_wire_envelope(&frame)?.client_command(1)?;
                    let mut reply = encode_command_error_result(1, 41, command.command_id, reason)?;
                    if has_payload {
                        let body_len = decode_wire_envelope(&reply)?.payload().len();
                        let length_index = reply.len() - body_len - 1;
                        assert_eq!(usize::from(reply[length_index]), body_len);
                        // Add field 5, the CommandResult payload, to the otherwise valid refusal.
                        let unexpected_payload = [0x2a, 2, 8, 1];
                        reply[length_index] += unexpected_payload.len() as u8;
                        reply.extend(unexpected_payload);
                    }
                    write_frame(&mut server, &reply).await?;
                    Ok::<(), BoxError>(())
                });
                let mut session = Session::admit(client, admission_with(&[9])?).await?;
                let result = session.gated_command(9, 14, &[8, 1, 24, 1]).await;
                if has_payload {
                    assert!(
                        matches!(result, Err(SessionError::SessionUnusable)),
                        "{result:?}"
                    );
                    assert!(!session.is_usable());
                } else {
                    assert!(
                        matches!(result, Err(SessionError::CommandRefused { code }) if code == reason.code()),
                        "{result:?}"
                    );
                    assert!(session.is_usable());
                }
                peer.await??;
            }
        }
        Ok(())
    })?
}

#[test]
fn market_reply_mirrored_into_domain_28_is_applied_not_rejected() -> Result<(), BoxError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                let reply = |action, code| market::MarketReply {
                    action,
                    code,
                    offer: [0; 16],
                    rows: Vec::new(),
                };
                // The join snapshot the dispatch sends for domain 28, at revision 1.
                let joined = market::encode_reply(&reply(0, 11))
                    .map_err(|e| format!("market snapshot: {e:?}"))?;
                let wares = reply(1, 1);
                let mirrored = wares.clone();
                let (client, mut server) = tokio::io::duplex(64 * 1024);
                let peer = tokio::spawn(async move {
                    join_peer_with(
                        &mut server,
                        &[63],
                        &[63],
                        &[],
                        (1, spatial(0)),
                        &[(market::STATE_DOMAIN_MARKET, 1, 1, joined)],
                    )
                    .await?;
                    // Like the dispatch outbound path: CommandResult, then the domain 28 mirror.
                    let frame = read_frame(&mut server).await?;
                    let command = decode_wire_envelope(&frame)?.client_command(1)?;
                    assert_eq!(command.command_type, market::COMMAND_TYPE_MARKET);
                    let payload = market::encode_reply(&mirrored)
                        .map_err(|e| format!("market reply: {e:?}"))?;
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
                    write_frame(
                        &mut server,
                        &encode_state_delta(1, 42, market::STATE_DOMAIN_MARKET, 1, 2, 1, &payload)?,
                    )
                    .await?;
                    let frame = read_frame(&mut server).await?;
                    let command = decode_wire_envelope(&frame)?.client_command(1)?;
                    write_frame(
                        &mut server,
                        &encode_command_result(
                            1,
                            43,
                            command.command_id,
                            CommandStatus::Accepted,
                            &payload,
                        )?,
                    )
                    .await?;
                    Ok::<(), BoxError>(())
                });
                let mut session = Session::admit(client, admission_with(&[63])?).await?;
                let request = market::encode_request(market::MarketRequest {
                    action: 1,
                    definition: 0,
                    offer: [0; 16],
                    amount: 0,
                    price: 0,
                    anonymous: false,
                    page: 0,
                })
                .map_err(|e| format!("market request: {e:?}"))?;
                // The second command reads past the mirrored delta the first one left queued.
                for _ in 0..2 {
                    let result = session
                        .gated_command(
                            market::CAPABILITY_MARKET_V1,
                            market::COMMAND_TYPE_MARKET,
                            &request,
                        )
                        .await?;
                    assert_eq!(
                        market::decode_reply(&result.payload)
                            .map_err(|e| format!("market decode: {e:?}"))?,
                        wares
                    );
                }
                let mirrored =
                    market::encode_reply(&wares).map_err(|e| format!("market mirror: {e:?}"))?;
                assert!(session.take_events().iter().any(|event| matches!(
                    event,
                    SessionEvent::GatedSnapshotReplaced(delta)
                        if delta.base_revision == 1
                            && delta.new_revision == 2
                            && delta.value.domain_id == market::STATE_DOMAIN_MARKET
                            && delta.value.payload == mirrored
                )));
                peer.await??;
                Ok(())
            })?
        })?
        .join()
        .map_err(|_| "market session test thread panicked")?
}

#[test]
fn stash_reply_mirrored_into_domain_27_is_applied_not_rejected() -> Result<(), BoxError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                let reply = |outcome, page| stash::StashReply {
                    outcome,
                    stowed_quantity: 0,
                    transaction: None,
                    page,
                    has_more: false,
                    rows: Vec::new(),
                };
                let opened = reply(stash::StashOutcome::Opened, 0);
                let refreshed = reply(stash::StashOutcome::Opened, 1);
                let (first, second) = (opened.clone(), refreshed.clone());
                let (client, mut server) = tokio::io::duplex(64 * 1024);
                let peer = tokio::spawn(async move {
                    join_peer(&mut server, &[62], &[62], &[]).await?;
                    // Like the dispatch outbound path: CommandResult, then the domain 27 mirror.
                    for (sequence, base, value) in [(41, 0, first), (43, 1, second)] {
                        let frame = read_frame(&mut server).await?;
                        let command = decode_wire_envelope(&frame)?.client_command(1)?;
                        assert_eq!(command.command_type, stash::COMMAND_TYPE_STASH_INTENT);
                        let payload = stash::encode_stash_reply(&value)
                            .map_err(|e| format!("stash reply: {e:?}"))?;
                        write_frame(
                            &mut server,
                            &encode_command_result(
                                1,
                                sequence,
                                command.command_id,
                                CommandStatus::Accepted,
                                &payload,
                            )?,
                        )
                        .await?;
                        write_frame(
                            &mut server,
                            &encode_state_delta(
                                1,
                                sequence + 1,
                                stash::DOMAIN_STASH,
                                base,
                                base + 1,
                                1,
                                &payload,
                            )?,
                        )
                        .await?;
                    }
                    Ok::<(), BoxError>(())
                });
                let mut session = Session::admit(client, admission_with(&[62])?).await?;
                for expected in [&opened, &refreshed] {
                    let result = session
                        .gated_command(
                            stash::CAPABILITY_STASH_V1,
                            stash::COMMAND_TYPE_STASH_INTENT,
                            &[],
                        )
                        .await?;
                    assert_eq!(
                        &stash::decode_stash_reply(&result.payload)
                            .map_err(|e| format!("stash decode: {e:?}"))?,
                        expected
                    );
                }
                let mirrored = stash::encode_stash_reply(&opened)
                    .map_err(|e| format!("stash mirror: {e:?}"))?;
                assert!(matches!(
                    session.take_events().as_slice(),
                    [SessionEvent::GatedSnapshotReplaced(delta)]
                        if delta.base_revision == 0
                            && delta.new_revision == 1
                            && delta.value.domain_id == stash::DOMAIN_STASH
                            && delta.value.payload == mirrored
                ));
                peer.await??;
                Ok(())
            })?
        })?
        .join()
        .map_err(|_| "stash session test thread panicked")?
}

#[test]
fn npc_quote_details_deliver_large_windows_and_reject_overlimit_quantities() -> Result<(), BoxError>
{
    npc_quote_boundary(1, 10_000, [0x90, 0x4e])?;
    npc_quote_boundary(2, 5_000, [0x88, 0x27])
}

fn npc_quote_boundary(
    count: u32,
    maximum_quantity: u32,
    boundary: [u8; 2],
) -> Result<(), BoxError> {
    block_on(async {
        use oteryn_protocol_oteryn::{npc_service, trade_details::NpcQuoteDetails};
        let capabilities = &[3, 4, 6, 501];
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let peer = tokio::spawn(async move {
            join_peer_with(
                &mut server,
                capabilities,
                capabilities,
                &[],
                item_snapshot(vec![])?,
                &[(8, 1, 1, vec![])],
            )
            .await
        });
        let mut session = Session::admit(client, admission_with(capabilities)?).await?;
        peer.await??;
        let window = npc_service::NpcTradeWindow {
            open: Some((
                EntityRef {
                    identity: [9; 16],
                    generation: 2,
                },
                7,
            )),
            offers: vec![
                npc_service::NpcOffer {
                    item_definition_ref: 5,
                    side: NpcTradeSide::Buy,
                    count,
                    unit_price: 12,
                };
                // q115 train 2 raised MAX_OFFERS to 1,382 (30,446-byte plain window), so
                // 300 detailed offers keep the window above it; 200 before.
                300
            ],
            details: vec![
                NpcQuoteDetails {
                    nested_sell_units: 0,
                    name: "a".repeat(128),
                    maximum_quantity,
                    packed: None,
                };
                300
            ],
        };
        let mut bytes = npc_service::encode_npc_trade_window_for(&window, true)
            .map_err(|error| format!("{error:?}"))?;
        assert!(bytes.len() > npc_service::MAX_NPC_TRADE_WINDOW_BYTES);
        let frame = encode_state_delta(1, 41, 8, 1, 2, 1, &bytes)?;
        assert!(matches!(
            session.apply_state_delta(41, decode_wire_envelope(&frame)?.payload())?,
            SessionEvent::NpcTradeWindow(delta) if delta.value == window
        ));
        let quantity = bytes.len() - 2;
        assert_eq!(&bytes[quantity..], &boundary);
        bytes[quantity] += 1;
        let frame = encode_state_delta(1, 42, 8, 2, 3, 1, &bytes)?;
        assert!(matches!(
            session.apply_state_delta(42, decode_wire_envelope(&frame)?.payload()),
            Err(SessionError::SessionUnusable)
        ));
        assert!(session.gated_revisions.contains(&(8, 2)));
        Ok(())
    })?
}

#[test]
fn lethal_vitals_delta_exposes_the_occurrence_only_after_negotiation() -> Result<(), BoxError> {
    use actor_spell::CAPABILITY_DEATH_OCCURRENCE_V1;
    block_on(async {
        let supported = &[CAPABILITY_DEATH_OCCURRENCE_V1];
        let lethal = ActorVitals {
            max_health: 150,
            death_occurrence_id: Some(uuid_v7(12)),
            ..ActorVitals::default()
        };
        let payload = actor_spell::encode_actor_vitals_delta(&lethal, true)
            .map_err(|error| format!("{error:?}"))?;
        let frame = encode_state_delta(1, 41, 3, 1, 2, 1, &payload)?;
        for selected in [false, true] {
            let (client, mut server) = tokio::io::duplex(64 * 1024);
            let initial = actor_spell::encode_actor_vitals(&ActorVitals {
                health: 150,
                ..lethal
            })
            .map_err(|error| format!("{error:?}"))?;
            let peer = tokio::spawn(async move {
                join_peer_with(
                    &mut server,
                    supported,
                    if selected { supported } else { &[] },
                    &[],
                    (1, spatial(0)),
                    &[(3, 1, 1, initial)],
                )
                .await
            });
            let mut session = Session::admit(client, admission_with(supported)?).await?;
            peer.await??;
            let event = session.apply_state_delta(41, decode_wire_envelope(&frame)?.payload());
            if selected {
                assert!(
                    matches!(event?, SessionEvent::ActorVitals(delta) if delta.value == lethal)
                );
                let anonymous = ActorVitals {
                    death_occurrence_id: None,
                    ..lethal
                };
                let payload = actor_spell::encode_actor_vitals(&anonymous)
                    .map_err(|error| format!("{error:?}"))?;
                let frame = encode_state_delta(1, 42, 3, 2, 3, 1, &payload)?;
                assert!(matches!(
                    session.apply_state_delta(42, decode_wire_envelope(&frame)?.payload())?,
                    SessionEvent::ActorVitals(delta) if delta.value == anonymous
                ));
                assert_eq!(session.actor_vitals(), Some(&anonymous));
            } else {
                assert!(event.is_err());
                assert_eq!(
                    session.actor_vitals().map(|current| current.health),
                    Some(150)
                );
            }
        }
        Ok(())
    })?
}

include!("../../client-ui/src/features/0745-npc-shop-receipt/tests.rs");
include!("../../client-ui/src/features/0746-bed-receipt/tests.rs");

fn receipt_variant_uses_parent_command(kind: u32) -> Result<(), BoxError> {
    use oteryn_protocol_oteryn::{npc_shop as shop, server_modal as bed};
    const LEGACY: &[u32] = &[
        3,
        shop::CAPABILITY_NPC_SHOP_V1,
        92,
        bed::CAPABILITY_SERVER_MODAL_V1,
    ];
    const SUPPORTED: &[u32] = &[
        3,
        shop::CAPABILITY_NPC_SHOP_V1,
        92,
        bed::CAPABILITY_SERVER_MODAL_V1,
        shop::CAPABILITY_NPC_SHOP_RECEIPT_V1,
        bed::CAPABILITY_BED_RECEIPT_V1,
    ];
    let shop = kind == shop::COMMAND_TYPE_NPC_SHOP;
    let sale = shop::ReceiptReply::Sold { units: 8, gold: 32 };
    let sleep = bed::BedReceiptReply::Committed { slept_at_ms: 123 };
    let extension = if shop {
        shop::CAPABILITY_NPC_SHOP_RECEIPT_V1
    } else {
        bed::CAPABILITY_BED_RECEIPT_V1
    };
    std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
        block_on(async {
            for selected in [LEGACY, SUPPORTED] {
                let (client, mut server) = tokio::io::duplex(65536);
                let peer = tokio::spawn(async move {
                    join_peer_with(
                        &mut server,
                        SUPPORTED,
                        selected,
                        &[],
                        (1, spatial(0)),
                        &[
                            (7, 0, 1, npc_service::encode_npc_conversation(&Default::default())
                                .map_err(|error| format!("{error:?}"))?),
                            (8, 0, 1, Vec::new()),
                            (57, 0, 1, vec![8, 1]),
                        ],
                    ).await?;
                    if selected == SUPPORTED {
                        let frame = read_frame(&mut server).await?;
                        let command = decode_wire_envelope(&frame)?.client_command(1)?;
                        assert_eq!((command.command_type, command.command_id), (kind, 7));
                        assert_eq!(command.payload[0], if shop { 0 } else { 2 });
                        assert_eq!(&command.payload[1..17], uuid_v7(1).as_slice());
                        assert_eq!(&command.payload[17..], &7_u64.to_be_bytes());
                        let reply = if shop { sale.encode() } else { sleep.encode() };
                        write_frame(&mut server, &encode_command_result(1, 41, 7, CommandStatus::Accepted, &reply)?).await?;
                    }
                    Ok::<(), BoxError>(())
                });
                let mut session = Session::admit(client, admission_with(SUPPORTED)?).await?;
                let key = session.next_command_receipt_key()?;
                let result = if shop {
                    session.npc_shop_receipt(key).await.map(|reply| reply == Some(sale))
                } else {
                    session.bed_sleep_receipt(key).await.map(|reply| reply == Some(sleep))
                };
                if selected == SUPPORTED {
                    assert!(result?);
                } else {
                    assert!(matches!(result,
                        Err(SessionError::CapabilityNotSelected { capability }) if capability == extension
                    ));
                    assert_eq!(session.next_command_receipt_key()?, key);
                }
                peer.await??;
            }
            Ok(())
        })?
    })?.join().map_err(|_| "receipt session test panicked")?
}
