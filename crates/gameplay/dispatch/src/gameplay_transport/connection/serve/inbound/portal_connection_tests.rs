use super::*;
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, WorldObjectTarget, decode_use_result,
    encode_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::{decode_step_result, encode_step_intent};
use oteryn_protocol_oteryn::{decode_command_result, decode_liveness_probe, encode_liveness_ack};
use std::time::Duration;

fn run(test: impl AsyncFnOnce() -> TestResult + Send + 'static) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()?
                .block_on(test())
        })?
        .join()
        .map_err(|_| "portal connection test thread panicked")?
}

async fn command_results(
    owner: &SlowOwner,
    command_type: u32,
    payload: &[u8],
) -> TestResult<Vec<(u64, CommandStatus, Vec<u8>)>> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let session = admitted(true)?;
    for id in [1, 2] {
        write_frame(&mut client, &command_frame(id, command_type, payload)?).await?;
    }
    tokio::io::AsyncWriteExt::shutdown(&mut client).await?;
    let end = serve_admitted_actor(&mut server, session, owner, IDLE_LIVENESS, None).await;
    drop(server);
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    let mut frames = FrameReader::default();
    let mut results = Vec::new();
    while let Ok(bytes) = frames.next(&mut client).await {
        let envelope = decode_wire_envelope(&bytes)?;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(envelope.payload())?;
            results.push((reply.command_id, reply.status, reply.payload.to_vec()));
        }
    }
    Ok(results)
}

#[test]
fn item_use_with_an_unknown_outcome_is_never_acknowledged() -> TestResult {
    run(async || {
        let authority = SlowOwner::default();
        let payload = encode_use_intent(&WorldObjectTarget {
            placement: b"guild-portal".to_vec(),
            expected_revision: 0,
        })
        .map_err(|error| format!("{error:?}"))?;
        authority.event_use_unknown.set(true);
        let results = command_results(&authority, COMMAND_TYPE_USE_INTENT, &payload).await?;
        assert!(results.is_empty(), "unknown USE outcome was acknowledged");
        assert_eq!(authority.event_use_calls.get(), 1);
        Ok(())
    })
}

#[test]
fn retryable_item_use_refusal_keeps_the_command_stream() -> TestResult {
    run(async || {
        let authority = SlowOwner::default();
        let payload = encode_use_intent(&WorldObjectTarget {
            placement: b"guild-portal".to_vec(),
            expected_revision: 0,
        })
        .map_err(|error| format!("{error:?}"))?;
        authority.event_use_rejected.set(true);
        let results = command_results(&authority, COMMAND_TYPE_USE_INTENT, &payload).await?;
        assert_eq!(results.len(), 2, "retryable USE ended the command stream");
        for ((id, status, payload), expected_id) in results.iter().zip([1, 2]) {
            assert_eq!(*id, expected_id);
            assert_eq!(*status, CommandStatus::Rejected);
            assert_eq!(decode_use_result(payload), Ok(UseDisposition::Rejected));
        }
        assert_eq!(authority.event_use_calls.get(), 2);
        // An unknown outcome after the retryable refusals is still never acknowledged.
        authority.event_use_rejected.set(false);
        authority.event_use_unknown.set(true);
        let results = command_results(&authority, COMMAND_TYPE_USE_INTENT, &payload).await?;
        assert!(results.is_empty(), "unknown USE outcome was acknowledged");
        assert_eq!(authority.event_use_calls.get(), 3);
        Ok(())
    })
}

#[test]
fn step_with_an_unchanged_spatial_refresh_keeps_session() -> TestResult {
    run(async || {
        let authority = SlowOwner::default();
        let payload = encode_step_intent(StepDirection::East);
        // A busy live map poll after the committed step reports "unchanged".
        authority.move_once.set(true);
        let results =
            command_results(&authority, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, &payload).await?;
        assert_eq!(
            results.len(),
            2,
            "the post-commit map read ended the session"
        );
        assert_eq!(authority.step_calls.get(), 2);
        assert_eq!(results[0].0, 1);
        assert_eq!(results[0].1, CommandStatus::Accepted);
        assert_eq!(
            decode_step_result(&results[0].2),
            Ok(StepDisposition::Moved)
        );
        assert_eq!(results[1].0, 2);
        assert_eq!(results[1].1, CommandStatus::Rejected);
        assert_eq!(
            decode_step_result(&results[1].2),
            Ok(StepDisposition::Rejected)
        );
        authority.move_once.set(true);
        authority.map_failure.set(Some(MapViewError::Position));
        let results =
            command_results(&authority, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, &payload).await?;
        assert_eq!(
            results.len(),
            1,
            "an invalid map position must close the session"
        );
        assert_eq!(authority.step_calls.get(), 3);
        Ok(())
    })
}

#[test]
fn liveness_probe_answered_during_slow_durability_pass() -> TestResult {
    run(async || {
        let authority = SlowOwner {
            probe_pass: Some(tokio::sync::Notify::new()),
            ..SlowOwner::default()
        };
        let policy = LivenessPolicy {
            interval: Duration::from_millis(100),
            missed_limit: 1,
        };
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let session = admitted(false)?;
        let served = async {
            let end = serve_admitted_actor(&mut server, session, &authority, policy, None).await;
            drop(server);
            end
        };
        let peer = async {
            let mut frames = FrameReader::default();
            let mut probes = Vec::new();
            tokio::time::timeout(policy.interval * 4, async {
                while probes.len() < 2 {
                    let bytes = frames.next(&mut client).await?;
                    let envelope = decode_wire_envelope(&bytes)?;
                    if envelope.message_type() == MessageType::LivenessProbe {
                        let id = decode_liveness_probe(envelope.payload())?;
                        probes.push(id);
                        write_frame(&mut client, &encode_liveness_ack(1, id, 0)?).await?;
                    }
                }
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
            })
            .await
            .map_err(|_| "two probes must complete while the durability pass is pending")??;
            assert_eq!(probes, [1, 2]);
            assert!(authority.probe_pass_active.get());
            let command = command_frame(
                1,
                COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                &encode_step_intent(StepDirection::East),
            )?;
            write_frame(&mut client, &command).await?;
            authority
                .probe_pass
                .as_ref()
                .ok_or("pass release")?
                .notify_one();
            loop {
                let bytes = frames.next(&mut client).await?;
                let envelope = decode_wire_envelope(&bytes)?;
                if envelope.message_type() == MessageType::CommandResult {
                    assert_eq!(decode_command_result(envelope.payload())?.command_id, 1);
                    break;
                }
            }
            drop(client);
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
        };
        let (end, result) = tokio::join!(served, peer);
        result?;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        assert_eq!(authority.step_calls.get(), 1);
        Ok(())
    })
}
