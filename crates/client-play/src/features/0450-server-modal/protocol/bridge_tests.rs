use super::{tests::Peer, *};
use crate::play::play_channel;

type Result = std::result::Result<(), Box<dyn std::error::Error>>;

#[test]
fn shared_modal_answers_actual_session_and_rejects_duplicate_and_closed_bridge() -> Result {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let (link, _commands, outbox) = play_channel();
            link.use_shared_frontend();
            let mut peer = Peer::default();
            let mut driver = Driver::new(true).with_outbox(&outbox);
            driver.poll(&mut peer).await?;
            let projected = link.server_modal_panel().ok_or("projected server modal")?;
            let answer = Answer {
                dialog_id: 73,
                button_id: 4,
                choice_id: Some(9),
            };
            assert!(!link.server_modal_submit(projected.revision + 1, answer, Entry::default()));
            assert!(!link.server_modal_submit(
                projected.revision,
                Answer {
                    choice_id: Some(10),
                    ..answer
                },
                Entry::default()
            ));
            assert!(link.server_modal_submit(projected.revision, answer, Entry::default()));
            assert!(!link.server_modal_submit(projected.revision, answer, Entry::default()));
            assert!(link.server_modal_panel().ok_or("queued")?.queued);
            assert_eq!(
                driver.poll(&mut peer).await?,
                Some(Completion::Answered(answer))
            );
            assert_eq!(peer.answers, 1);
            assert!(link.server_modal_panel().is_none());
            drop(driver);
            assert!(!link.server_modal_submit(projected.revision, answer, Entry::default()));
            Ok(())
        })
}

#[test]
fn shared_input_submission_validates_and_keeps_the_first_queued_entry() -> Result {
    use super::tests::AmountPeer;
    use oteryn_client_runtime::server_modal::input::{InputAnswer, InputValue};
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let (link, _commands, outbox) = play_channel();
            link.use_shared_frontend();
            let mut peer = AmountPeer::default();
            let mut driver = Driver::new(true).with_input(true).with_outbox(&outbox);
            driver.poll(&mut peer).await?;
            let projected = link.server_modal_panel().ok_or("amount modal")?;
            let answer = Answer {
                dialog_id: 31,
                button_id: 1,
                choice_id: None,
            };
            let entry = Entry {
                value: Some(InputValue::Amount(12)),
                dont_show_again: true,
            };
            assert!(!link.server_modal_submit(
                projected.revision,
                answer,
                Entry {
                    value: Some(InputValue::Amount(21)),
                    dont_show_again: false
                }
            ));
            assert!(link.server_modal_submit(projected.revision, answer, entry));
            assert!(!link.server_modal_submit(
                projected.revision,
                answer,
                Entry {
                    value: Some(InputValue::Amount(15)),
                    dont_show_again: false
                }
            ));
            driver.poll(&mut peer).await?;
            let sent = InputAnswer::decode(&peer.answer.ok_or("sent input")?)
                .map_err(|_| "input payload")?;
            assert_eq!(sent.value, Some(InputValue::Amount(12)));
            assert!(sent.dont_show_again);
            Ok(())
        })
}

#[test]
fn a_new_driver_rejects_the_old_revision_even_when_server_reuses_dialog_id() -> Result {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let (link, _commands, outbox) = play_channel();
            link.use_shared_frontend();
            let mut first = Driver::new(true).with_outbox(&outbox);
            first.poll(&mut Peer::default()).await?;
            let old = link.server_modal_panel().ok_or("first descriptor")?;
            drop(first);
            let mut next = Driver::new(true).with_outbox(&outbox);
            let mut peer = Peer::default();
            next.poll(&mut peer).await?;
            let current = link.server_modal_panel().ok_or("new descriptor")?;
            assert!(current.revision > old.revision);
            let answer = Answer {
                dialog_id: 73,
                button_id: 4,
                choice_id: Some(9),
            };
            assert!(!link.server_modal_submit(old.revision, answer, Entry::default()));
            assert!(link.server_modal_submit(current.revision, answer, Entry::default()));
            next.poll(&mut peer).await?;
            assert_eq!(peer.answers, 1);
            Ok(())
        })
}

#[test]
fn bed_answer_reads_original_receipt_after_readmission()
-> std::result::Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use crate::play::{PlayLink, run_session, tests::tests_audit::wire_admission};
    use oteryn_protocol_oteryn::{self as wire, server_modal as bed};
    use oteryn_session::{CommandStatus, read_frame, write_frame};

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let world = "00000000-0000-7000-8000-000000000014";
                    for selected in [false, true] {
                        let mut caps = vec![6, 450, 505];
                        if selected {
                            caps.push(bed::CAPABILITY_BED_RECEIPT_V1);
                        }
                        let (session, mut peer) = wire_admission(1, &caps, None).await?;
                        let session = session?;
                        let mut original = session.next_command_receipt_key()?;
                        let (link, incoming, outbox) =
                            PlayLink::admitted_play_channel(world, "receipt-bed");
                        link.use_shared_frontend();
                        let task = tokio::spawn(run_session(session, incoming, outbox));
                        let frame =
                            tokio::time::timeout(Duration::from_secs(2), read_frame(&mut peer))
                                .await??;
                        let query = wire::decode_wire_envelope(&frame)?.client_command(1)?;
                        assert_eq!(query.command_type, bed::COMMAND_TYPE_SERVER_MODAL_QUERY);
                        let dialog = bed::Reply::Dialog(bed::Dialog {
                            id: 1,
                            title: "Choose a Skill".into(),
                            message: "Please choose a skill for offline training:".into(),
                            choices: vec![(1, "Fist Fighting and Shielding".into())],
                            buttons: vec![(1, "Okay".into()), (2, "Cancel".into())],
                            default_button: Some(1),
                            cancel_button: Some(2),
                            image: None,
                        })
                        .encode()
                        .map_err(|e| format!("{e:?}"))?;
                        write_frame(
                            &mut peer,
                            &wire::encode_command_result(
                                1,
                                41,
                                query.command_id,
                                CommandStatus::Accepted,
                                &dialog,
                            )?,
                        )
                        .await?;
                        let modal = tokio::time::timeout(Duration::from_secs(2), async {
                            loop {
                                if let Some(modal) = link.server_modal_panel() {
                                    break modal;
                                }
                                tokio::task::yield_now().await;
                            }
                        })
                        .await?;
                        let answer = Answer {
                            dialog_id: 1,
                            button_id: 1,
                            choice_id: Some(1),
                        };
                        assert!(link.server_modal_submit(modal.revision, answer, Entry::default()));
                        let frame =
                            tokio::time::timeout(Duration::from_secs(2), read_frame(&mut peer))
                                .await??;
                        let sent = wire::decode_wire_envelope(&frame)?.client_command(1)?;
                        assert_eq!(sent.command_type, bed::COMMAND_TYPE_SERVER_MODAL_ANSWER);
                        assert_eq!(
                            bed::Answer::decode(sent.payload).map_err(|e| format!("{e:?}"))?,
                            answer
                        );
                        original.original_command_id = sent.command_id.try_into()?;
                        drop(peer);
                        task.await?;

                        let (session, mut peer) = wire_admission(2, &caps, None).await?;
                        let (link, incoming, outbox) =
                            PlayLink::admitted_play_channel(world, "receipt-bed");
                        link.use_shared_frontend();
                        let task = tokio::spawn(run_session(session?, incoming, outbox));
                        let frame =
                            tokio::time::timeout(Duration::from_secs(2), read_frame(&mut peer))
                                .await??;
                        let command = wire::decode_wire_envelope(&frame)?.client_command(2)?;
                        assert_eq!(command.command_type, bed::COMMAND_TYPE_SERVER_MODAL_QUERY);
                        if selected {
                            assert_eq!(
                                bed::decode_bed_receipt_query(command.payload),
                                Some(original)
                            );
                            let body =
                                bed::BedReceiptReply::Committed { slept_at_ms: 123 }.encode();
                            write_frame(
                                &mut peer,
                                &wire::encode_command_result(
                                    2,
                                    41,
                                    command.command_id,
                                    CommandStatus::Accepted,
                                    &body,
                                )?,
                            )
                            .await?;
                            tokio::time::timeout(Duration::from_secs(2), async {
                                while !link
                                    .chat_panel()
                                    .feedback
                                    .as_deref()
                                    .is_some_and(|text| text.contains("Offline training started"))
                                {
                                    tokio::task::yield_now().await;
                                }
                            })
                            .await?;
                        } else {
                            assert!(bed::decode_query(command.payload).is_ok());
                        }
                        drop(peer);
                        task.await?;
                    }
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "bed receipt scenario panicked")?
}

#[cfg(bevy_shell)]
#[test]
fn force_disconnect_after_sleep_ack_keeps_training_confirmation()
-> std::result::Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use crate::play::{PlayLink, mailbox::lock, run_session, tests::tests_audit::wire_admission};
    use oteryn_protocol_oteryn::{self as wire, server_modal as bed};
    use oteryn_session::{CommandStatus, read_frame, write_frame};

    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        tokio::runtime::Builder::new_current_thread().enable_all().start_paused(true).build()?
            .block_on(async {
                let world = "00000000-0000-7000-8000-000000000014";
                let caps = [6, 21, 450, 505, bed::CAPABILITY_BED_RECEIPT_V1];
                let (session, mut peer) = wire_admission(1, &caps, None).await?;
                let session = session?;
                let (link, incoming, outbox) =
                    PlayLink::admitted_play_channel(world, "sleep-force-after-ack");
                link.use_shared_frontend();
                let task = tokio::spawn(run_session(session, incoming, outbox));
                let frame =
                    tokio::time::timeout(Duration::from_secs(2), read_frame(&mut peer))
                        .await??;
                let query = wire::decode_wire_envelope(&frame)?.client_command(1)?;
                assert_eq!(query.command_type, bed::COMMAND_TYPE_SERVER_MODAL_QUERY);
                let dialog = bed::Reply::Dialog(bed::Dialog {
                    id: 1,
                    title: "Choose a Skill".into(),
                    message: "Please choose a skill for offline training:".into(),
                    choices: vec![(1, "Fist Fighting and Shielding".into())],
                    buttons: vec![(1, "Okay".into()), (2, "Cancel".into())],
                    default_button: Some(1),
                    cancel_button: Some(2),
                    image: None,
                })
                .encode()
                .map_err(|e| format!("{e:?}"))?;
                write_frame(
                    &mut peer,
                    &wire::encode_command_result(
                        1,
                        41,
                        query.command_id,
                        CommandStatus::Accepted,
                        &dialog,
                    )?,
                )
                .await?;
                let modal = tokio::time::timeout(Duration::from_secs(2), async {
                    loop {
                        if let Some(modal) = link.server_modal_panel() {
                            break modal;
                        }
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                let answer = Answer {
                    dialog_id: 1,
                    button_id: 1,
                    choice_id: Some(1),
                };
                assert!(link.server_modal_submit(modal.revision, answer, Entry::default()));
                let frame =
                    tokio::time::timeout(Duration::from_secs(2), read_frame(&mut peer))
                        .await??;
                let sent = wire::decode_wire_envelope(&frame)?.client_command(1)?;
                assert_eq!(sent.command_type, bed::COMMAND_TYPE_SERVER_MODAL_ANSWER);
                assert_eq!(
                    bed::Answer::decode(sent.payload).map_err(|e| format!("{e:?}"))?,
                    answer
                );
                link.set_session_task(task.abort_handle());
                let (observed, outcomes) = tokio::sync::oneshot::channel();
                crate::play::session_loop::SLEEP_ACK_BOUNDARY.with(|hook| {
                    hook.replace(Some(Box::new(move || {
                        link.request_logout();
                        let forced = lock(&link.mailbox).logout_gate().requested_at();
                        let forced = forced.is_some_and(|sent| link.force_disconnect(sent));
                        assert!(observed.send((forced, link.terminal_report(), link.terminal_outcomes())).is_ok());
                    })));
                });
                let reply = bed::Reply::AnsweredAndLoggedOut(answer).encode()
                    .map_err(|error| format!("{error:?}"))?;
                write_frame(&mut peer, &wire::encode_command_result(
                    1, 42, sent.command_id, CommandStatus::Accepted, &reply,
                )?).await?;
                let (forced, report, summary) =
                    tokio::time::timeout(Duration::from_secs(2), outcomes).await??;
                assert!(forced, "Force Disconnect must claim the terminal state");
                assert_eq!(report.ok_or("terminal report")?.end, crate::play::PlayEnd::LogoutUnconfirmed);
                assert!(summary.contains("Offline training started"), "{summary}");
                assert!(!summary.contains("The sleep action may have completed"), "{summary}");
                if let Err(error) = task.await {
                    assert!(error.is_cancelled());
                }
                Ok(())
            })
    })?.join().map_err(|_| "sleep disconnect scenario panicked")?
}

/// The server drops an expired dialog and refuses every answer to it, Cancel included. The
/// player must not stay behind a window the server no longer has.
#[test]
fn a_refused_answer_asks_the_server_for_the_dialog_again()
-> std::result::Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use crate::play::{PlayLink, play_channel, run_session, tests::tests_audit::wire_admission};
    use oteryn_protocol_oteryn::{self as wire, server_modal as bed};
    use oteryn_session::{CommandStatus, read_frame, write_frame};
    use tokio::io::DuplexStream;
    type Error = Box<dyn std::error::Error + Send + Sync>;

    async fn request(peer: &mut DuplexStream, kind: u32) -> std::result::Result<u64, Error> {
        // Well below the five seconds of the ordinary poll.
        let frame = tokio::time::timeout(Duration::from_secs(1), read_frame(peer)).await??;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, kind);
        Ok(command.command_id)
    }
    async fn reply(
        peer: &mut DuplexStream,
        id: u64,
        status: CommandStatus,
        payload: &[u8],
    ) -> std::result::Result<(), Error> {
        let frame = wire::encode_command_result(1, id + 34, id, status, payload)?;
        Ok(write_frame(peer, &frame).await?)
    }
    async fn until(
        link: &PlayLink,
        ready: impl Fn(Option<&ServerModalPanel>) -> bool,
    ) -> std::result::Result<Option<ServerModalPanel>, Error> {
        Ok(tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                let panel = link.server_modal_panel();
                if ready(panel.as_ref()) {
                    break panel;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await?)
    }

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(async {
                    let dialog = bed::Reply::Dialog(bed::Dialog {
                        id: 1,
                        title: "Choose a Skill".into(),
                        message: "Please choose a skill for offline training:".into(),
                        choices: vec![(1, "Fist Fighting and Shielding".into())],
                        buttons: vec![(1, "Okay".into()), (2, "Cancel".into())],
                        default_button: Some(1),
                        cancel_button: Some(2),
                        image: None,
                    })
                    .encode()
                    .map_err(|e| format!("{e:?}"))?;
                    let none = bed::Reply::None.encode().map_err(|e| format!("{e:?}"))?;
                    let cancel = Answer {
                        dialog_id: 1,
                        button_id: 2,
                        choice_id: None,
                    };
                    let (session, mut peer) = wire_admission(1, &[6, 450, 505], None).await?;
                    let (link, incoming, outbox) = play_channel();
                    link.use_shared_frontend();
                    tokio::spawn(run_session(session?, incoming, outbox));
                    let id = request(&mut peer, bed::COMMAND_TYPE_SERVER_MODAL_QUERY).await?;
                    reply(&mut peer, id, CommandStatus::Accepted, &dialog).await?;
                    let shown = until(&link, |panel| panel.is_some()).await?.ok_or("dialog")?;

                    // The server still has the dialog: the player keeps it and can answer again.
                    assert!(link.server_modal_submit(shown.revision, cancel, Entry::default()));
                    let id = request(&mut peer, bed::COMMAND_TYPE_SERVER_MODAL_ANSWER).await?;
                    reply(&mut peer, id, CommandStatus::Rejected, &[]).await?;
                    let id = request(&mut peer, bed::COMMAND_TYPE_SERVER_MODAL_QUERY).await?;
                    reply(&mut peer, id, CommandStatus::Accepted, &dialog).await?;
                    let kept = until(&link, |panel| {
                        panel.is_some_and(|panel| panel.panel.pending.is_none())
                    })
                    .await?
                    .ok_or("kept dialog")?;
                    assert!(kept.panel.feedback.is_some(), "the refusal is not shown");

                    // The dialog expired: the same Cancel frees the player.
                    assert!(link.server_modal_submit(kept.revision, cancel, Entry::default()));
                    let id = request(&mut peer, bed::COMMAND_TYPE_SERVER_MODAL_ANSWER).await?;
                    reply(&mut peer, id, CommandStatus::Rejected, &[]).await?;
                    let id = request(&mut peer, bed::COMMAND_TYPE_SERVER_MODAL_QUERY).await?;
                    reply(&mut peer, id, CommandStatus::Accepted, &none).await?;
                    until(&link, |panel| panel.is_none()).await?;
                    assert!(!link.server_modal_active());
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "refused answer test panicked")?
}

/// The answer and the check after it both stay without a reply: the player is told, can move
/// again, and the next checks become rare.
#[tokio::test(start_paused = true)]
async fn an_unanswered_dialog_frees_the_player_and_polls_rarely() -> Result {
    use crate::play::mailbox::{
        lock,
        logout::{ExchangeSlot, unsent::Fate},
    };
    let given_up = || Err(SessionError::LogoutInterrupted { sent: true });
    let (link, _commands, outbox) = play_channel();
    link.use_shared_frontend();
    let mut driver = Driver::new(true).with_outbox(&outbox);
    lock(&link.mailbox).server_modal.panel.active = Some(ui::Dialog {
        id: 1,
        title: "Test server dialog".into(),
        message: "Leave?".into(),
        choices: Vec::new(),
        buttons: vec![(1, "Close".into())],
        default_button: None,
        cancel_button: Some(1),
        image: None,
    });
    let shown = link.server_modal_panel().ok_or("dialog")?;
    let answer = Answer {
        dialog_id: 1,
        button_id: 1,
        choice_id: None,
    };
    assert!(link.server_modal_submit(shown.revision, answer, Entry::default()));
    let attempt = outbox
        .fixture_take_ordered_slot(ExchangeSlot::Modal)
        .ok_or("answer")?;
    assert!(outbox.hold_exchange_reply(attempt.id, given_up()).is_err());
    let kept = link.server_modal_panel().ok_or("kept dialog")?;
    assert!(!kept.queued);
    assert_eq!(kept.panel.feedback, Some(Fate::Unknown.text()));

    driver.drive_registered();
    let query = outbox.next_registered_exchange().ok_or("check")?;
    assert!(outbox.hold_exchange_reply(query.id, given_up()).is_err());
    assert!(!link.server_modal_active(), "the player cannot move");
    assert_eq!(
        link.chat_panel().feedback.as_deref(),
        Some(Fate::Unknown.text())
    );

    tokio::time::advance(Duration::from_secs(6)).await;
    driver.drive_registered();
    assert!(outbox.next_registered_exchange().is_none());
    tokio::time::advance(Duration::from_secs(25)).await;
    driver.drive_registered();
    assert!(outbox.next_registered_exchange().is_some());
    Ok(())
}
