//! Deadline regressions for browse retry while visibility refresh remains active.

use super::*;
use std::collections::VecDeque;
use tokio::io::AsyncWriteExt;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn browse_retry_waits_the_full_four_hundred_milliseconds_after_walk_completion() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            tokio::time::pause();
            let walk_finished = tokio::time::Instant::now();
            let mut deadline = WaitDeadline::new(walk_finished + WALK_USE_RETRY_DELAY);
            assert_eq!(deadline.due - walk_finished, Duration::from_millis(400));
            let mut wait = std::pin::pin!(deadline.next(std::future::pending::<()>()));
            tokio::time::advance(Duration::from_millis(399)).await;
            assert!(
                std::future::poll_fn(|context| std::task::Poll::Ready(
                    std::future::Future::poll(wait.as_mut(), context).is_pending(),
                ))
                .await
            );
            tokio::time::advance(Duration::from_millis(1)).await;
            assert_eq!(wait.await, None);
            // Tokio 1.53.1 rounds deadlines up to its next millisecond tick
            // (vendor/tokio-1.53.1/src/runtime/time/source.rs:17-20). The paused
            // executor may therefore wake one tick after the exact 400 ms due time.
            let elapsed = tokio::time::Instant::now() - walk_finished;
            assert!(elapsed >= Duration::from_millis(400));
            assert!(elapsed <= Duration::from_millis(400) + Duration::from_millis(1));
        });
    Ok(())
}

#[test]
fn browse_retry_deadline_progresses_after_a_slow_owner_refresh() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            tokio::time::pause();
            let due = tokio::time::Instant::now() + Duration::from_millis(400);
            let mut deadline = WaitDeadline::new(due);
            assert_eq!(
                deadline.next(std::future::ready("visibility")).await,
                Some("visibility")
            );
            // A healthy but slow database read can outlast both the 250 ms visibility cadence
            // and the retry delay. A newly ready visibility tick must not win again.
            tokio::time::advance(Duration::from_millis(600)).await;
            let calls = std::cell::Cell::new(0);
            let another_refresh = std::future::poll_fn(|_| {
                calls.set(calls.get() + 1);
                std::task::Poll::Ready("visibility")
            });
            assert_eq!(deadline.next(another_refresh).await, None);
            assert_eq!(calls.get(), 0);
        });
    Ok(())
}

#[test]
fn browse_retry_deadline_probe_prioritizes_held_input_without_waiting() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let (mut server, mut client) = tokio::io::duplex(64);
            let mut frames = FrameReader::default();
            let mut held = VecDeque::from([(vec![1, 2], true, tokio::time::Instant::now())]);
            client.write_all(&[0, 0, 0, 3, 7, 8, 9]).await?;
            match ready_input(&mut server, &mut frames, &mut held, Some(0)).await {
                Some(poll::Next::Held(frame, behind_step, _)) => {
                    assert_eq!(frame, [1, 2]);
                    assert!(behind_step);
                }
                _ => return Err("held client input must keep priority".into()),
            }
            match ready_input(&mut server, &mut frames, &mut held, Some(0)).await {
                Some(poll::Next::Frame(frame)) => assert_eq!(frame?, [7, 8, 9]),
                _ => {
                    return Err(
                        "complete client frame must reach normal cancellation handling".into(),
                    );
                }
            }
            assert!(
                ready_input(&mut server, &mut frames, &mut held, Some(0))
                    .await
                    .is_none()
            );
            Ok(())
        })
}

#[test]
fn browse_retry_deadline_probe_retains_partial_frames_and_reports_disconnect() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let (mut server, mut client) = tokio::io::duplex(64);
            let mut frames = FrameReader::default();
            let mut held = VecDeque::new();
            client.write_all(&[0, 0]).await?;
            assert!(
                ready_input(&mut server, &mut frames, &mut held, Some(0))
                    .await
                    .is_none()
            );
            client.write_all(&[0, 3, 7]).await?;
            assert!(
                ready_input(&mut server, &mut frames, &mut held, Some(0))
                    .await
                    .is_none()
            );
            client.write_all(&[8, 9]).await?;
            match ready_input(&mut server, &mut frames, &mut held, Some(0)).await {
                Some(poll::Next::Frame(frame)) => assert_eq!(frame?, [7, 8, 9]),
                _ => return Err("partial frame must remain buffered across the deadline".into()),
            }
            drop(client);
            assert!(matches!(
                ready_input(&mut server, &mut frames, &mut held, Some(0)).await,
                Some(poll::Next::Frame(Err(_)))
            ));
            Ok(())
        })
}

#[test]
fn autowalk_previous_ordinal_replay_preserves_pending_walk() -> TestResult {
    super::super::poll::tests::run(|| async {
        use super::super::poll::tests::{SlowSerene, admitted, observation};
        use crate::gameplay_transport::session_ingress::{
            CommandAction, SessionCommandStream, SessionCommands,
        };
        use oteryn_protocol_oteryn::{
            ClientCommandValue, ClientCommandView, encode_client_command,
        };

        let authority = SlowSerene::default();
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let mut admitted = admitted()?;
        let actor = admitted.runtime_actor.ok_or("fixture actor")?;
        let mut session = setup::prepare(
            &mut server,
            &mut admitted,
            &authority,
            IDLE_LIVENESS,
            actor,
            observation(),
            integrity::Integrity::default(),
        )
        .await
        .map_err(|_| "prepare connection")?;
        let ledger = SessionCommands::default();
        session.commands = SessionCommandStream::open(Some(&ledger), &admitted)
            .ok_or("open retained command stream")?;
        let generation = session.generation;
        assert!(matches!(
            session.commands.begin(1, generation, 0, false),
            Ok(CommandAction::Execute)
        ));
        let result = encode_command_result(generation, 1, 1, CommandStatus::Accepted, &[])?;
        session
            .commands
            .terminalize(1, &result)
            .ok_or("retain command 1")?;
        session.sequence = 1;
        session.admitted.continuity.server_sequence = 1;
        assert!(matches!(
            session.commands.begin_command(
                ClientCommandView {
                    command_id: 2,
                    command_type: COMMAND_TYPE_USE_INTENT,
                    payload: &[],
                },
                &session.admitted,
                1,
                false,
            ),
            Ok(CommandAction::Execute)
        ));

        let command = ClientCommandValue {
            command_id: 1,
            command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            payload: &oteryn_protocol_oteryn::world_spatial::encode_step_intent(
                StepDirection::East,
            ),
        };
        assert!(
            session
                .selected_capabilities
                .command_selected(command.command_type)
        );
        let frame = encode_client_command(generation, &command)?;
        write_frame(&mut client, &frame).await?;
        let due = tokio::time::Instant::now() + Duration::from_millis(1);
        let mut lookahead = WalkLookahead::default();
        assert!(
            wait_until(
                &mut server,
                &authority,
                &mut session,
                2,
                due,
                &mut lookahead
            )
            .await
            .map_err(|_| "wait for walk")?,
            "a replay of command 1 must leave walk 2 active"
        );
        assert_eq!(session.held.front().map(|queued| &queued.0), Some(&frame));

        let successor = encode_client_command(
            generation,
            &ClientCommandValue {
                command_id: 3,
                ..command
            },
        )?;
        write_frame(&mut client, &successor).await?;
        let retry_at = tokio::time::Instant::now() + WALK_USE_RETRY_DELAY;
        assert!(
            !wait_until(
                &mut server,
                &authority,
                &mut session,
                2,
                retry_at,
                &mut lookahead
            )
            .await
            .map_err(|_| "wait to retry USE")?,
            "manual step 3 must cancel walk 2 before the USE retry"
        );
        assert!(tokio::time::Instant::now() < retry_at);
        assert!(
            session
                .held
                .iter()
                .map(|entry| &entry.0)
                .eq([&frame, &successor])
        );

        // A retried walk can start with both frames already in the queue.
        let due = tokio::time::Instant::now();
        let mut lookahead = WalkLookahead::default();
        assert!(
            !wait_until(
                &mut server,
                &authority,
                &mut session,
                2,
                due,
                &mut lookahead
            )
            .await
            .map_err(|_| "check queued input")?,
            "the queued replay must leave the following manual step eligible to cancel"
        );
        assert!(
            session
                .held
                .iter()
                .map(|entry| &entry.0)
                .eq([&frame, &successor])
        );
        Ok(())
    })
    .map_err(|error| error.to_string().into())
}

#[test]
fn autowalk_unselected_receipt_successor_preserves_pending_walk() -> TestResult {
    super::super::poll::tests::run(|| async {
        use super::super::poll::tests::{SlowSerene, admitted, observation};
        let authority = SlowSerene::default();
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let mut admitted = admitted()?;
        let actor = admitted.runtime_actor.ok_or("fixture actor")?;
        let mut session = setup::prepare(
            &mut server, &mut admitted, &authority, IDLE_LIVENESS, actor,
            observation(), integrity::Integrity::default(),
        ).await.map_err(|_| "prepare connection")?;
        let command = oteryn_protocol_oteryn::ClientCommandValue {
            command_id: 2,
            command_type: oteryn_protocol_oteryn::weapon_proficiency_receipt::COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT,
            payload: &[],
        };
        assert!(!session.selected_capabilities.command_selected(command.command_type));
        let frame = oteryn_protocol_oteryn::encode_client_command(session.generation, &command)?;
        let duplicate = oteryn_protocol_oteryn::encode_client_command(
            session.generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: command.command_id,
                command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                payload: &oteryn_protocol_oteryn::world_spatial::encode_step_intent(StepDirection::East),
            },
        )?;
        write_frame(&mut client, &frame).await?;
        write_frame(&mut client, &duplicate).await?;
        let due = tokio::time::Instant::now() + Duration::from_millis(1);
        let mut lookahead = WalkLookahead::default();
        assert!(wait_until(&mut server, &authority, &mut session, 1, due, &mut lookahead)
            .await.map_err(|_| "wait for walk")?);
        assert!(session.held.iter().map(|entry| &entry.0).eq([&frame, &duplicate]));
        Ok(())
    }).map_err(|error| error.to_string().into())
}
