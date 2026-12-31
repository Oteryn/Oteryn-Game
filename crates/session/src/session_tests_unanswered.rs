// A command the server never answers: its wait ends while probes keep the link alive.

const UNANSWERED_DEADLINE: Duration = Duration::from_millis(400);

/// The peer's stream, and the ID and type of the command that followed the unanswered one.
type NextCommand = (DuplexStream, u64, u32);

/// Admits with logout selected, then answers nothing to command 7 but keeps probing until the
/// next command arrives, which it returns.
async fn probing_peer(mut server: DuplexStream) -> Result<NextCommand, BoxError> {
    const SELECTED: &[u32] = &[logout::CAPABILITY_LOGOUT_V1];
    join_peer(&mut server, SELECTED, SELECTED, &[]).await?;
    read_frame(&mut server).await?;
    let mut probe = 0;
    loop {
        probe += 1;
        write_frame(
            &mut server,
            &oteryn_protocol_oteryn::encode_liveness_probe(1, probe)?,
        )
        .await?;
        let frame = read_frame(&mut server).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::ClientCommand {
            let command = envelope.client_command(1)?;
            let found = (command.command_id, command.command_type);
            // The acknowledgement of the last probe is still behind this command.
            read_frame(&mut server).await?;
            return Ok((server, found.0, found.1));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn unanswered_session() -> Result<
    (
        Session<DuplexStream>,
        tokio::task::JoinHandle<Result<NextCommand, BoxError>>,
    ),
    BoxError,
> {
    let (client, server) = tokio::io::duplex(64 * 1024);
    let peer = tokio::spawn(probing_peer(server));
    let mut admission = admission()?;
    admission.supported_capabilities = &[logout::CAPABILITY_LOGOUT_V1];
    admission.deadline = UNANSWERED_DEADLINE;
    Ok((Session::admit(client, admission).await?, peer))
}

#[test]
fn a_logout_leaves_after_a_command_that_only_probes_follow() -> Result<(), BoxError> {
    block_on(async {
        let (mut session, peer) = unanswered_session().await?;
        let step =
            tokio::time::timeout(Duration::from_secs(5), session.step(StepDirection::East)).await?;
        assert!(matches!(
            step,
            Err(SessionError::LogoutInterrupted { sent: true })
        ));
        let answers = tokio::spawn(async move {
            let (mut server, id, kind) = peer.await??;
            assert_eq!((id, kind), (8, logout::COMMAND_TYPE_LOGOUT_INTENT));
            // The late answer of the step comes first and must not answer the logout.
            for frame in [
                encode_command_result(
                    1,
                    41,
                    7,
                    CommandStatus::Accepted,
                    &encode_step_result(StepDisposition::Blocked),
                )?,
                encode_command_result(
                    1,
                    42,
                    8,
                    CommandStatus::Accepted,
                    &logout::encode_logout_result(LogoutResult::Accepted)
                        .map_err(|error| format!("logout: {error:?}"))?,
                )?,
            ] {
                write_frame(&mut server, &frame).await?;
            }
            Ok::<_, BoxError>(server)
        });
        let outcome = session.logout().await?;
        assert_eq!(
            (outcome.command_id, outcome.result),
            (8, Some(LogoutResult::Accepted))
        );
        drop(answers.await??);
        Ok(())
    })?
}

#[test]
fn a_late_answer_on_an_idle_session_is_dropped_once() -> Result<(), BoxError> {
    block_on(async {
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let peer = tokio::spawn(async move {
            join_peer(&mut server, &[13], &[], &[]).await?;
            read_frame(&mut server).await?;
            write_frame(
                &mut server,
                &oteryn_protocol_oteryn::encode_liveness_probe(1, 1)?,
            )
            .await?;
            read_frame(&mut server).await?;
            Ok::<_, BoxError>(server)
        });
        let mut admission = admission()?;
        admission.deadline = UNANSWERED_DEADLINE;
        let mut session = Session::admit(client, admission).await?;
        assert!(matches!(
            session.step(StepDirection::East).await,
            Err(SessionError::LogoutInterrupted { sent: true })
        ));
        let mut server = peer.await??;
        let late = |sequence| {
            encode_command_result(
                1,
                sequence,
                7,
                CommandStatus::Accepted,
                &encode_step_result(StepDisposition::Blocked),
            )
        };
        write_frame(&mut server, &late(41)?).await?;
        session.service_liveness(Duration::from_millis(50)).await?;
        assert_eq!(session.last_server_sequence(), 41);
        write_frame(&mut server, &late(42)?).await?;
        assert!(matches!(
            session.service_liveness(Duration::from_millis(50)).await,
            Err(SessionError::UnexpectedMessage { .. })
        ));
        Ok(())
    })?
}

#[test]
fn a_silent_server_still_ends_the_session() -> Result<(), BoxError> {
    block_on(async {
        let (client, peer) = script_peer(vec![Step::ReadCommand]);
        let mut admission = admission()?;
        admission.deadline = Duration::from_millis(100);
        let mut session = Session::admit(client, admission).await?;
        assert!(matches!(
            session.step(StepDirection::East).await,
            Err(SessionError::Timeout("CommandResult"))
        ));
        assert!(!session.is_usable());
        drop(session);
        peer.await??;
        Ok(())
    })?
}

#[test]
fn a_wake_ends_the_idle_wait_at_once_but_never_cuts_a_frame() -> Result<(), BoxError> {
    block_on(async {
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let peer = tokio::spawn(async move {
            join_peer(&mut server, &[13], &[], &[]).await?;
            Ok::<_, BoxError>(server)
        });
        let mut session = Session::admit(client, admission()?).await?;
        let mut server = peer.await??;
        let started = tokio::time::Instant::now();
        session
            .service_liveness_until_woken(
                Duration::from_secs(10),
                tokio::time::sleep(Duration::from_millis(5)),
            )
            .await?;
        assert!(started.elapsed() < Duration::from_secs(5));

        let mut probe = Vec::new();
        write_frame(
            &mut probe,
            &oteryn_protocol_oteryn::encode_liveness_probe(1, 1)?,
        )
        .await?;
        let tail = probe.split_off(3);
        server.write_all(&probe).await?;
        let sending = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            server.write_all(&tail).await.map(|()| server)
        });
        session
            .service_liveness_until_woken(
                Duration::from_secs(10),
                tokio::time::sleep(Duration::from_millis(5)),
            )
            .await?;
        let mut server = sending.await??;
        let answer = read_frame(&mut server).await?;
        assert_eq!(
            decode_wire_envelope(&answer)?.message_type(),
            MessageType::LivenessAck,
            "the frame that had started was read to its end"
        );
        Ok(())
    })?
}

/// A caller that keeps a confirmed result drops the error of the read behind it, so the cut must
/// show again on the next call.
#[test]
fn a_lost_connection_is_reported_by_every_later_call() -> Result<(), BoxError> {
    block_on(async {
        let (client, mut server) = tokio::io::duplex(64 * 1024);
        let peer = tokio::spawn(async move {
            join_peer(&mut server, &[13], &[], &[]).await?;
            read_frame(&mut server).await?;
            Ok::<_, BoxError>(())
        });
        let mut session = Session::admit(client, admission()?).await?;
        assert!(matches!(
            session.step(StepDirection::East).await,
            Err(SessionError::Io(_))
        ));
        peer.await??;
        assert!(!session.is_usable());
        assert!(matches!(
            session.service_liveness(Duration::ZERO).await,
            Err(SessionError::Io(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof
        ));
        Ok(())
    })?
}
