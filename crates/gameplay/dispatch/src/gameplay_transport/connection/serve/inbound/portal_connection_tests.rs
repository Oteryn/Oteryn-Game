use super::*;
use oteryn_protocol_oteryn::world_spatial::encode_step_intent;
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
