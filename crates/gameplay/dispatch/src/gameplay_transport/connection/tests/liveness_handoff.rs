//! Acks that cross a scope handoff on one socket, through the real Channel and House loops.
//!
//! A resumed session has connection generation 2, while the scope it is handed to starts at
//! generation 1. The ack of a probe sent just before the handoff still carries generation 2.
use super::*;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{ConnectionGeneration, RuntimeScopeRefV1, ScopeOwnershipGeneration};
use crate::gameplay_transport::tcp_tls::read_frame;
use oteryn_protocol_oteryn::encode_liveness_ack;
use oteryn_protocol_oteryn::house_transfer::{
    CAPABILITY_HOUSE_TRANSFER_V1, COMMAND_TYPE_HOUSE_TRANSFER,
};
use std::collections::VecDeque;
use std::time::Duration;

type TestResult = Result<(), Box<dyn Error>>;

/// The applied sequence of every late ack: the destination has already passed it, so an ack
/// that is not ignored would reach the NPC reply owner with it.
const LATE_APPLIED: u64 = 1;

#[derive(Default)]
struct HandoffAuthority {
    destinations: RefCell<VecDeque<AdmittedSession>>,
    applied: RefCell<Vec<(GameSessionId, u64)>>,
    /// How long the account check of a due probe takes.
    account_check: Cell<Duration>,
    repaired: tokio::sync::Notify,
}

impl HandoffAuthority {
    fn to(destinations: impl IntoIterator<Item = AdmittedSession>) -> Self {
        Self {
            destinations: RefCell::new(destinations.into_iter().collect()),
            ..Self::default()
        }
    }
}

impl FreshAdmissionAuthority for HandoffAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(at(0))
    }

    async fn repair_pending_spells(&self, _: AdmittedSession) -> bool {
        self.repaired.notified().await;
        true
    }

    async fn account_closure_check(&self, _: AdmittedSession) -> bool {
        let check = self.account_check.get();
        if !check.is_zero() {
            tokio::time::sleep(check).await;
        }
        false
    }

    async fn house_scope_ack(&self, _: AdmittedSession) -> Result<Option<(u64, Vec<u8>)>, ()> {
        Ok(Some((1, vec![1])))
    }

    async fn house_transfer(
        &self,
        _: AdmittedSession,
        _: u64,
        _: &[u8],
    ) -> crate::gameplay_transport::house_transfer::TransferResult {
        let next = self.destinations.borrow_mut().pop_front();
        crate::gameplay_transport::ReceiptOutcome::Committed((next, vec![1]))
    }

    fn npc_replies_acknowledged(&self, session: GameSessionId, applied: u64) {
        self.applied.borrow_mut().push((session, applied));
    }
}

/// One scope of the socket: its session, and a House instance or the Channel.
fn scope(house: bool, tag: u8, generation: u64) -> Result<AdmittedSession, Box<dyn Error>> {
    let mut admitted = positioned()?;
    admitted.game_session_id = GameSessionId::decode(&uuid_v7(tag))?;
    admitted.continuity.connection_generation = generation;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[CAPABILITY_HOUSE_TRANSFER_V1],
    )
    .ok_or("House transfer selection")?;
    if house {
        admitted.item_fence = Some(CurrentCharacterItemFence {
            character_id: crate::domain::CharacterId::from_bytes(uuid_v7(0x65))?,
            game_session_id: admitted.game_session_id,
            connection_generation: ConnectionGeneration::new(generation)
                .map_err(|error| format!("{error:?}"))?,
            character_lease_generation: 1,
            runtime_scope: RuntimeScopeRefV1::instance(admitted.world_id, uuid_v7(0x64))
                .map_err(|error| format!("{error:?}"))?,
            scope_ownership_generation: ScopeOwnershipGeneration::new(1)
                .map_err(|error| format!("{error:?}"))?,
        });
    }
    Ok(admitted)
}

/// A resumed source and the generation 1 scope behind its House door.
fn resumed_pair(exit: bool) -> Result<(AdmittedSession, AdmittedSession), Box<dyn Error>> {
    Ok((scope(exit, 0x62, 2)?, scope(!exit, 0x63, 1)?))
}

/// Reads up to the next `wanted` frame and returns it.
async fn until(
    client: &mut DuplexStream,
    wanted: MessageType,
    generation: u64,
) -> Result<Vec<u8>, Box<dyn Error>> {
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == wanted {
            assert_eq!(envelope.connection_generation(), generation, "{wanted:?}");
            return Ok(frame);
        }
    }
}

async fn next_probe(client: &mut DuplexStream, generation: u64) -> Result<u64, Box<dyn Error>> {
    let frame = until(client, MessageType::LivenessProbe, generation).await?;
    let probe = decode_wire_envelope(&frame)?;
    Ok(oteryn_protocol_oteryn::decode_liveness_probe(
        probe.payload(),
    )?)
}

/// Every probe up to the end of the stream.
async fn remaining_probes(client: &mut DuplexStream) -> Result<Vec<u64>, Box<dyn Error>> {
    let mut probes = Vec::new();
    while let Ok(frame) = read_frame(client).await {
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::LivenessProbe {
            probes.push(oteryn_protocol_oteryn::decode_liveness_probe(
                envelope.payload(),
            )?);
        }
    }
    Ok(probes)
}

/// Sends the first command of `from`, which crosses the House door, and reads its result.
async fn cross_door(client: &mut DuplexStream, from: &AdmittedSession) -> TestResult {
    let generation = from.continuity.connection_generation;
    let intent = if from.item_fence.is_some() { 2 } else { 1 };
    let command = oteryn_protocol_oteryn::encode_client_command_for_session(
        generation,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id: 1,
            command_type: COMMAND_TYPE_HOUSE_TRANSFER,
            payload: &[8, intent, 18, 1, b'h'],
        },
        from.game_session_id.as_bytes(),
    )?;
    write_frame(client, &command).await?;
    let result = until(client, MessageType::CommandResult, generation).await?;
    let result = decode_wire_envelope(&result)?;
    assert_eq!(
        oteryn_protocol_oteryn::decode_command_result(result.payload())?.status,
        CommandStatus::Accepted
    );
    Ok(())
}

/// Crosses the door and reads the whole snapshot of `to`.
async fn hand_off(
    client: &mut DuplexStream,
    from: &AdmittedSession,
    to: &AdmittedSession,
) -> TestResult {
    cross_door(client, from).await?;
    let generation = to.continuity.connection_generation;
    until(client, MessageType::SnapshotCommit, generation).await?;
    Ok(())
}

/// Serves one socket from `source` on while `drive` plays its client.
async fn serve_socket(
    source: AdmittedSession,
    authority: &HandoffAuthority,
    drive: impl AsyncFnOnce(&mut DuplexStream) -> TestResult,
) -> Result<ConnectionEnd, Box<dyn Error>> {
    let (mut server, mut client) = tokio::io::duplex(1 << 16);
    let serving = async {
        let end = serve_admitted(&mut server, source, authority, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async {
        let generation = source.continuity.connection_generation;
        until(&mut client, MessageType::SnapshotCommit, generation).await?;
        drive(&mut client).await
    };
    let (end, driven) = tokio::time::timeout(IDLE_LIVENESS.interval * 20, async {
        tokio::join!(serving, driving)
    })
    .await?;
    driven.map_err(|error| format!("{error}; the connection ended as {end:?}"))?;
    Ok(end)
}

/// Runs `test` on a paused clock and a stack that holds both serve loops.
fn paused<F: Future<Output = TestResult> + 'static>(
    test: impl FnOnce() -> F + Send + 'static,
) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move {
                tokio::time::pause();
                test().await
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "liveness handoff test thread panicked")?
        .map_err(Into::into)
}

fn assert_left_open(end: &ConnectionEnd, last: &AdmittedSession) {
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(ended)
            if ended.game_session_id == last.game_session_id),
        "{end:?}"
    );
}

#[test]
fn a_resumed_session_answers_its_last_probe_after_the_house_door() -> TestResult {
    paused(|| async {
        for exit in [false, true] {
            let (source, destination) = resumed_pair(exit)?;
            let authority = HandoffAuthority::to([destination]);
            let end = serve_socket(source, &authority, async |client: &mut DuplexStream| {
                assert_eq!(next_probe(client, 2).await?, 1);
                hand_off(client, &source, &destination).await?;
                write_frame(client, &encode_liveness_ack(2, 1, LATE_APPLIED)?).await?;
                assert_eq!(next_probe(client, 1).await?, 2);
                write_frame(client, &encode_liveness_ack(1, 2, 0)?).await?;
                assert_eq!(next_probe(client, 1).await?, 3);
                client.shutdown().await?;
                Ok(())
            })
            .await?;
            assert_left_open(&end, &destination);
            assert_eq!(
                *authority.applied.borrow(),
                [(destination.game_session_id, 0)],
                "only the ack of the current scope counts, exit={exit}"
            );
        }
        Ok(())
    })
}

/// The Channel reads acks in a second place while the account check of a due probe runs.
#[test]
fn a_late_ack_during_the_account_check_of_the_next_probe_is_ignored() -> TestResult {
    paused(|| async {
        let (source, destination) = resumed_pair(true)?;
        let authority = HandoffAuthority::to([destination]);
        let end = serve_socket(source, &authority, async |client: &mut DuplexStream| {
            assert_eq!(next_probe(client, 2).await?, 1);
            hand_off(client, &source, &destination).await?;
            authority.account_check.set(Duration::from_millis(100));
            let sent = tokio::time::Instant::now() + IDLE_LIVENESS.interval;
            assert_eq!(next_probe(client, 1).await?, 2);
            assert!(tokio::time::Instant::now() < sent + Duration::from_millis(50));
            write_frame(client, &encode_liveness_ack(2, 1, LATE_APPLIED)?).await?;
            assert_eq!(next_probe(client, 1).await?, 3);
            client.shutdown().await?;
            Ok(())
        })
        .await?;
        assert_left_open(&end, &destination);
        assert!(authority.applied.borrow().is_empty());
        Ok(())
    })
}

/// The House entry may first repair a pending spell, which reads acks in its own loop.
#[test]
fn a_late_ack_during_the_spell_repair_of_the_destination_is_ignored() -> TestResult {
    paused(|| async {
        let (source, mut destination) = resumed_pair(false)?;
        destination.first_entry = FirstEntryOutcome::AwaitingSpellRepair;
        let authority = HandoffAuthority::to([destination]);
        let end = serve_socket(source, &authority, async |client: &mut DuplexStream| {
            assert_eq!(next_probe(client, 2).await?, 1);
            cross_door(client, &source).await?;
            write_frame(client, &encode_liveness_ack(2, 1, LATE_APPLIED)?).await?;
            // The paused clock moves only once the repair loop has read the ack.
            tokio::time::sleep(Duration::from_millis(1)).await;
            authority.repaired.notify_one();
            until(client, MessageType::SnapshotCommit, 1).await?;
            assert_eq!(next_probe(client, 1).await?, 2);
            client.shutdown().await?;
            Ok(())
        })
        .await?;
        assert_left_open(&end, &destination);
        assert!(authority.applied.borrow().is_empty());
        Ok(())
    })
}

#[test]
fn other_late_frames_still_close_the_destination() -> TestResult {
    use FoundationProtocolError::{MalformedEnvelope, StaleConnectionGeneration};

    paused(|| async {
        let step = u64::from(COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT);
        // The name, whether the destination has sent probe 2, the frame and its error.
        let cases = [
            (
                "an ID nobody sent",
                false,
                encode_liveness_ack(2, 2, LATE_APPLIED)?,
                StaleConnectionGeneration,
            ),
            (
                "an ID of the new scope in the old generation",
                true,
                encode_liveness_ack(2, 2, LATE_APPLIED)?,
                StaleConnectionGeneration,
            ),
            (
                "a generation this socket never had",
                false,
                encode_liveness_ack(3, 1, LATE_APPLIED)?,
                StaleConnectionGeneration,
            ),
            ("ID 0", false, ack(2, 0), MalformedEnvelope),
            (
                "a command of the old scope",
                false,
                command(2, 2, step, StepDirection::North),
                StaleConnectionGeneration,
            ),
        ];
        for exit in [false, true] {
            for (name, after_probe, frame, error) in &cases {
                let (source, destination) = resumed_pair(exit)?;
                let authority = HandoffAuthority::to([destination]);
                let end = serve_socket(source, &authority, async |client: &mut DuplexStream| {
                    assert_eq!(next_probe(client, 2).await?, 1);
                    hand_off(client, &source, &destination).await?;
                    if *after_probe {
                        assert_eq!(next_probe(client, 1).await?, 2);
                    }
                    write_frame(client, frame).await?;
                    Ok(())
                })
                .await?;
                assert!(
                    matches!(&end, ConnectionEnd::AdmittedThenClosed(ended, closed)
                        if ended.game_session_id == destination.game_session_id && closed == error),
                    "{name}, exit={exit}: {end:?}"
                );
                assert!(authority.applied.borrow().is_empty(), "{name}, exit={exit}");
            }
        }
        Ok(())
    })
}

#[test]
fn only_the_last_scope_may_answer_late_after_entry_and_exit() -> TestResult {
    paused(|| async {
        for from_last_scope in [true, false] {
            let street = scope(false, 0x61, 2)?;
            let house = scope(true, 0x62, 1)?;
            let back = scope(false, 0x63, 1)?;
            let authority = HandoffAuthority::to([house, back]);
            let end = serve_socket(street, &authority, async |client: &mut DuplexStream| {
                assert_eq!(next_probe(client, 2).await?, 1);
                hand_off(client, &street, &house).await?;
                assert_eq!(next_probe(client, 1).await?, 2);
                hand_off(client, &house, &back).await?;
                if from_last_scope {
                    write_frame(client, &encode_liveness_ack(1, 2, LATE_APPLIED)?).await?;
                    assert_eq!(next_probe(client, 1).await?, 3);
                    client.shutdown().await?;
                } else {
                    write_frame(client, &encode_liveness_ack(2, 1, LATE_APPLIED)?).await?;
                }
                Ok(())
            })
            .await?;
            if from_last_scope {
                assert_left_open(&end, &back);
            } else {
                assert!(
                    matches!(
                        end,
                        ConnectionEnd::AdmittedThenClosed(
                            _,
                            FoundationProtocolError::StaleConnectionGeneration
                        )
                    ),
                    "{end:?}"
                );
            }
            assert!(authority.applied.borrow().is_empty());
        }
        Ok(())
    })
}

#[test]
fn a_handoff_does_not_renew_the_time_a_silent_client_keeps_control() -> TestResult {
    paused(|| async {
        for exit in [false, true] {
            // Probe 2, answered or not when the client crosses the door, and the probes the
            // destination still sends before control is lost.
            for (answered, expected) in [(false, vec![3]), (true, vec![3, 4, 5])] {
                let (source, destination) = resumed_pair(exit)?;
                let authority = HandoffAuthority::to([destination]);
                let end = serve_socket(source, &authority, async |client: &mut DuplexStream| {
                    assert_eq!(next_probe(client, 2).await?, 1);
                    assert_eq!(next_probe(client, 2).await?, 2);
                    if answered {
                        write_frame(client, &encode_liveness_ack(2, 2, 0)?).await?;
                    }
                    hand_off(client, &source, &destination).await?;
                    assert_eq!(
                        remaining_probes(client).await?,
                        expected,
                        "answered={answered}, exit={exit}"
                    );
                    Ok(())
                })
                .await?;
                assert!(
                    matches!(&end, ConnectionEnd::AdmittedThenControlLost(ended)
                        if ended.game_session_id == destination.game_session_id),
                    "answered={answered}, exit={exit}: {end:?}"
                );
            }
        }
        Ok(())
    })
}
