#[test]
fn store_coin_history_uses_existing_gated_route_and_refuses_without_selection()
-> Result<(), BoxError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                use oteryn_protocol_oteryn::store;
                for selected in [false, true] {
                    let (client, mut server) = tokio::io::duplex(128 * 1024);
                    let peer = tokio::spawn(async move {
                        join_peer_with(
                            &mut server,
                            CLIENT_SUPPORTED_CAPABILITIES,
                            if selected { &[154] } else { &[] },
                            &[],
                            (1, spatial(0)),
                            &[],
                        )
                        .await?;
                        if selected {
                            let frame = read_frame(&mut server).await?;
                            let envelope = decode_wire_envelope(&frame)?;
                            let command = envelope.client_command(1)?;
                            assert_eq!(command.command_type, 184);
                            assert!(
                                store::decode_coin_history_request(command.payload)
                                    .map_err(|_| "ledger request")?
                                    .page_cursor
                                    .is_empty()
                            );
                            let payload =
                                store::encode_coin_history_page(&store::CoinHistoryPage {
                                    entries: vec![],
                                    next_page_cursor: String::new(),
                                })
                                .map_err(|_| "ledger page")?;
                            write_frame(
                                &mut server,
                                &encode_command_result(
                                    1,
                                    34 + command.command_id,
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
                    let request = store::encode_coin_history_request(&store::StoreHistoryRequest {
                        page_cursor: String::new(),
                    })
                    .map_err(|_| "request")?;
                    let result = session.gated_command(154, 184, &request).await;
                    if selected {
                        assert!(
                            store::decode_coin_history_page(&result?.payload)
                                .map_err(|_| "page")?
                                .entries
                                .is_empty()
                        );
                    } else {
                        assert!(matches!(
                            result,
                            Err(SessionError::CapabilityNotSelected { capability: 154 })
                        ));
                    }
                    peer.await??;
                }
                Ok::<(), BoxError>(())
            })?
        })?
        .join()
        .map_err(|_| "coin history selection thread failed")?
}

#[test]
fn store_busy_retries_with_fresh_commands_only_until_a_terminal_reply_or_bound()
-> Result<(), BoxError> {
    use oteryn_protocol_oteryn::{COMMAND_BUSY_REFUSAL, store};

    block_on(async {
        let purchase = b"store purchase input";
        let scenarios: &[&[(CommandStatus, &[u8])]] = &[
            &[
                (CommandStatus::Rejected, COMMAND_BUSY_REFUSAL),
                (CommandStatus::Accepted, b"purchased"),
            ],
            &[
                (CommandStatus::Rejected, COMMAND_BUSY_REFUSAL),
                (CommandStatus::Rejected, b""),
            ],
            &[(CommandStatus::Rejected, COMMAND_BUSY_REFUSAL); 4],
        ];
        for &replies in scenarios {
            let (client, mut server) = tokio::io::duplex(128 * 1024);
            let expected = replies.to_vec();
            let peer = tokio::spawn(async move {
                join_peer_with(
                    &mut server,
                    CLIENT_SUPPORTED_CAPABILITIES,
                    &[store::CAPABILITY_STORE_V1],
                    &[],
                    (1, spatial(0)),
                    &[],
                )
                .await?;
                let mut previous = None;
                for (status, payload) in expected {
                    let frame = read_frame(&mut server).await?;
                    let command = decode_wire_envelope(&frame)?.client_command(1)?;
                    assert_eq!(command.command_type, store::COMMAND_TYPE_STORE_PURCHASE);
                    assert_eq!(command.payload, purchase);
                    if let Some(previous) = previous {
                        assert_eq!(command.command_id, previous + 1);
                    }
                    previous = Some(command.command_id);
                    let frame = encode_command_result(
                        1,
                        34 + command.command_id,
                        command.command_id,
                        status,
                        payload,
                    )?;
                    write_frame(&mut server, &frame).await?;
                }
                assert!(
                    tokio::time::timeout(
                        std::time::Duration::from_millis(100),
                        read_frame(&mut server)
                    )
                    .await
                    .is_err()
                );
                Ok::<(), BoxError>(())
            });
            let mut parameters = admission()?;
            parameters.supported_capabilities = CLIENT_SUPPORTED_CAPABILITIES;
            let mut session = Session::admit(client, parameters).await?;
            let first_id = session.next_command_id();
            let mut seen = Vec::new();
            let (reply, _) = session
                .gated_store_purchase(purchase, |attempt, reply, frame| {
                    assert!(!frame.is_empty());
                    seen.push((
                        attempt,
                        reply.command_id,
                        reply.status,
                        reply.payload.clone(),
                    ));
                })
                .await?;
            assert_eq!(seen.len(), replies.len());
            for (index, ((attempt, command_id, status, payload), expected)) in
                seen.iter().zip(replies).enumerate()
            {
                assert_eq!(
                    (*attempt, *command_id),
                    (index + 1, first_id + index as u64)
                );
                assert_eq!((*status, payload.as_slice()), *expected);
            }
            let expected = replies.last().ok_or("missing terminal reply")?;
            assert_eq!((reply.status, reply.payload.as_slice()), *expected);
            peer.await??;
        }
        Ok::<(), BoxError>(())
    })?
}
