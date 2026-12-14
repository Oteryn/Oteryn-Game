#[test]
fn party_reset_reads_retired_command_after_signed_resume()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    party_reset_resume(false, None)?;
    party_reset_resume(true, None)
}

#[test]
fn signed_party_reset_replay_preserves_live_refusal_details()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use oteryn_session::refusal_detail::RefusalDetail;
    for detail in [RefusalDetail::NotPartyLeader, RefusalDetail::NotInParty, RefusalDetail::Busy] {
        party_reset_resume(true, Some(detail))?;
    }
    Ok(())
}

fn party_reset_resume(signed: bool, refusal: Option<oteryn_session::refusal_detail::RefusalDetail>)
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use crate::native_entry::test_support::Stack;
    use oteryn_protocol_oteryn::{self as wire, analyser_party as hunt};
    use oteryn_session::{CommandStatus, read_frame, write_frame};
    use std::sync::atomic::Ordering;
    use tokio::io::AsyncWriteExt;

    type Error = Box<dyn std::error::Error + Send + Sync>;
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
                let (sent, received) = std::sync::mpsc::channel();
                let stack =
                    Stack::start_with_game_script(Box::new(move |mut stream, index, first| {
                        let sent = sent.clone();
                        Box::pin(async move {
                            let result = async {
                                let generation = crate::native_entry::test_support::receipt_join(
                                    &mut stream,
                                    index,
                                    &first,
                                    &[10, 42, 66, 597, 744],
                                    signed,
                                    1,
                                )
                                .await?;
                                let frame = read_frame(&mut stream).await?;
                                let command = wire::decode_wire_envelope(&frame)?
                                    .client_command(generation)?;
                                assert_eq!(command.command_id, 1);
                                assert_eq!(
                                    command.command_type,
                                    hunt::COMMAND_TYPE_ANALYSER_PARTY_RESET
                                );
                                if index == 0 {
                                    assert_eq!(
                                        hunt::HuntRequest::decode(
                                            command.command_type,
                                            command.payload
                                        )?,
                                        hunt::HuntRequest::Reset
                                    );
                                } else {
                                    assert!(
                                        hunt::HuntRequest::decode(
                                            command.command_type,
                                            command.payload
                                        )
                                        .is_err()
                                    );
                                    let result = if let Some(detail) = refusal {
                                        let mut bytes = Vec::new();
                                        wire::refusal_detail::append_command_refusal_detail(
                                            &mut bytes, &[66, 744], detail,
                                        );
                                        bytes
                                    } else {
                                        hunt::HuntInterval {
                                            number: 2,
                                            elapsed_seconds: 0,
                                            source: hunt::ValuationSource::Market,
                                            members: Vec::new(),
                                        }.encode()?
                                    };
                                    write_frame(
                                        &mut stream,
                                        &wire::encode_command_result(
                                            generation,
                                            2,
                                            1,
                                            CommandStatus::DuplicateReplay,
                                            &result,
                                        )?,
                                    )
                                    .await?;
                                }
                                stream.shutdown().await?;
                                Ok::<_, Error>(())
                            }
                            .await;
                            let _ = sent.send(result.map_err(|error| error.to_string()));
                        })
                    }))
                    .map_err(|error| error.to_string())?;
                let client = crate::ClientBootstrap::new()?.with_native_login(stack.config());
                let (_, link) = client.start_play(client.request_gameplay_entry()?)?;
                let runtime = oteryn_client_runtime::ClientRuntime::new()?;
                runtime.block_on(async {
                    tokio::time::timeout(std::time::Duration::from_secs(3), async {
                        while !link.analyser_panel().capabilities.party_interval
                            || !link.party_panel().selected
                        {
                            tokio::task::yield_now().await;
                        }
                        assert!(link.analyser_select("party"));
                        link.analyser_open();
                        link.analyser_reset();
                        loop {
                            if matches!(link.poll(), Some(crate::play::PlayEvent::Ended(_))) {
                                break;
                            }
                            tokio::task::yield_now().await;
                        }
                    })
                    .await
                })??;
                received.recv_timeout(std::time::Duration::from_secs(1))??;
                assert_eq!(
                    stack.admissions.load(Ordering::SeqCst),
                    if signed { 2 } else { 1 },
                    "signed Reset recovery should open exactly one replacement connection"
                );
                if signed {
                    received.recv_timeout(std::time::Duration::from_secs(1))??;
                    let expected = refusal.map_or("Party hunt reset confirmed.", |detail| detail.reference_message());
                    assert_eq!(link.chat_panel().feedback.as_deref(), Some(expected));
                    #[cfg(bevy_shell)]
                    assert!(
                        link.terminal_outcomes()
                            .contains(expected)
                    );
                } else {
                    assert!(link.chat_panel().feedback.is_none());
                }
                client.shutdown();
                stack.finish();
            Ok(())
        })?
        .join()
        .map_err(|_| "Party hunt receipt scenario panicked")?
}
