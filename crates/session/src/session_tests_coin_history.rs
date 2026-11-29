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
fn store_busy_replays_the_original_command_and_empty_refusal_does_not() -> Result<(), BoxError> {
    use oteryn_protocol_oteryn::{
        COMMAND_BUSY_REFUSAL, command_replay::encode_duplicate_replay, store,
    };

    block_on(async {
        let (client, mut server) = tokio::io::duplex(128 * 1024);
        let requested = store::CAPABILITY_STORE_V1;
        let kind = store::COMMAND_TYPE_STORE_PURCHASE;
        let peer = tokio::spawn(async move {
            join_peer_with(
                &mut server,
                CLIENT_SUPPORTED_CAPABILITIES,
                &[requested],
                &[],
                (1, spatial(0)),
                &[],
            )
            .await?;
            let first = read_frame(&mut server).await?;
            let original = decode_wire_envelope(&first)?.client_command(1)?;
            assert_eq!(original.command_type, kind);
            let busy = encode_command_result(
                1,
                34 + original.command_id,
                original.command_id,
                CommandStatus::Rejected,
                COMMAND_BUSY_REFUSAL,
            )?;
            write_frame(&mut server, &busy).await?;
            let frame = read_frame(&mut server).await?;
            let replay = decode_wire_envelope(&frame)?.client_command(1)?;
            assert_eq!(
                (replay.command_id, replay.command_type, replay.payload),
                (original.command_id, kind, original.payload)
            );
            write_frame(
                &mut server,
                &encode_duplicate_replay(1, 35 + original.command_id, &busy)?,
            )
            .await?;
            Ok::<(), BoxError>(())
        });
        let mut parameters = admission()?;
        parameters.supported_capabilities = CLIENT_SUPPORTED_CAPABILITIES;
        let mut session = Session::admit(client, parameters).await?;
        let payload = b"store purchase input";
        let busy = session.gated_command(requested, kind, payload).await?;
        let empty = GatedCommandResult {
            payload: Vec::new(),
            ..busy.clone()
        };
        assert!(matches!(
            session.replay_busy_store_purchase(&empty, payload).await,
            Err(SessionError::InconsistentCommandResult { .. })
        ));
        let (replay, _) = session.replay_busy_store_purchase(&busy, payload).await?;
        assert_eq!(replay.status, CommandStatus::DuplicateReplay);
        assert_eq!(replay.payload, COMMAND_BUSY_REFUSAL);
        assert_eq!(session.next_command_id(), busy.command_id + 1);
        peer.await??;
        Ok::<(), BoxError>(())
    })?
}
