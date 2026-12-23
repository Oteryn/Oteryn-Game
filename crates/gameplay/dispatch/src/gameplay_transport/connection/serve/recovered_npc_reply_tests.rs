use super::*;
use crate::gameplay_transport::capabilities::OfferedCapability;
use crate::gameplay_transport::raid_notices::ServerMessageConnection;
use oteryn_protocol_oteryn::{
    hireling::CAPABILITY_HIRELING_V1, npc_service::CAPABILITY_NPC_SERVICE_V1,
};
use std::cell::Cell;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::{io::ReadBuf, time::Instant};

#[derive(Default)]
struct ReplyAuthority {
    sent: Cell<u64>,
    writing: Cell<Option<u64>>,
}

impl FreshAdmissionAuthority for ReplyAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(observation())
    }

    async fn activity_scope_snapshot(
        &self,
        _: AdmittedSession,
    ) -> Result<crate::gameplay_transport::connection::ActivityScopeProjection, ()> {
        tokio::time::sleep(Duration::from_secs(4)).await;
        Ok(crate::gameplay_transport::connection::ActivityScopeProjection::Unclassified)
    }

    async fn house_scope_ack(&self, _: AdmittedSession) -> Result<Option<(u64, Vec<u8>)>, ()> {
        tokio::time::sleep(Duration::from_secs(4)).await;
        Ok(Some((1, vec![1])))
    }

    fn recovered_npc_reply(&self, _: GameSessionId) -> Option<(u64, NpcConversation)> {
        let command = self.sent.get() + 1;
        let reply = (command <= 2).then_some(command);
        self.writing.set(reply);
        reply.map(|command| {
            (
                command,
                NpcConversation {
                    open: None,
                    lines: vec![format!("Quest reply {command}")],
                },
            )
        })
    }

    fn npc_reply_sent(&self, _: GameSessionId, command: u64, _: u64) {
        assert_eq!(command, self.sent.get() + 1);
        self.sent.set(command);
    }
}

fn observation() -> WorldSpatialObservation {
    WorldSpatialObservation {
        content_generation: [1; 32],
        actor_position: oteryn_protocol_oteryn::world_spatial::ActorPosition {
            x: 0,
            y: 0,
            floor: 7,
        },
    }
}

struct Peer<'a> {
    authority: &'a ReplyAuthority,
    stall_second: bool,
    pending_once: bool,
    pended: bool,
    stalled: bool,
}

impl AsyncWrite for Peer<'_> {
    fn poll_write(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Poll::Ready(Ok(bytes.len()))
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        if self.authority.writing.get() == Some(2) {
            if self.pending_once {
                self.pending_once = false;
                self.pended = true;
                context.waker().wake_by_ref();
                return Poll::Pending;
            }
            if self.stall_second {
                self.stalled = true;
                return Poll::Pending;
            }
        }
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

impl AsyncRead for Peer<'_> {
    fn poll_read(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        _: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[derive(Clone, Copy)]
enum JoinPath {
    Channel,
    House,
}

impl JoinPath {
    async fn join(
        self,
        stream: &mut Peer<'_>,
        authority: &ReplyAuthority,
        mut admitted: AdmittedSession,
        deadline: Instant,
    ) -> Result<(), Box<ConnectionEnd>> {
        let mut integrity = integrity::Integrity::default();
        match self {
            Self::Channel => {
                let Some(actor) = admitted.runtime_actor else {
                    return Err(Box::new(ServeEnd::Disconnected.finish(admitted)));
                };
                crate::durability::with_holder_deadline(
                    deadline,
                    Box::pin(setup::prepare(
                        stream,
                        &mut admitted,
                        authority,
                        REPLY_LIVENESS,
                        actor,
                        observation(),
                        integrity,
                    )),
                )
                .await
                .map(|_| ())
                .map_err(|end| Box::new(end.finish(admitted)))
            }
            Self::House => {
                let mut messages: Option<ServerMessageConnection<'_, ReplyAuthority>> = None;
                Box::pin(house_transfer::serve(
                    stream,
                    admitted,
                    authority,
                    authority,
                    &mut messages,
                    house_transfer::Join {
                        policy: REPLY_LIVENESS,
                        integrity: &mut integrity,
                        require_session_binding: false,
                        deadline: Some(deadline),
                        repaired_io: None,
                        liveness: &mut Liveness::new(REPLY_LIVENESS),
                    },
                ))
                .await
                .map(|_| ())
            }
        }
    }
}

/// A liveness policy whose stall bound (300 ms) fits under the replay watchdog.
const REPLY_LIVENESS: LivenessPolicy = LivenessPolicy {
    interval: Duration::from_millis(100),
    missed_limit: 3,
};

fn assert_reply_deadline(path: JoinPath) -> Result<(), String> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()
                .map_err(|error| error.to_string())?
                .block_on(async {
                    let id = [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16];
                    let world_id = WorldId::decode(&id).map_err(|error| format!("{error:?}"))?;
                    let channel_id =
                        ChannelId::decode(&id).map_err(|error| format!("{error:?}"))?;
                    let mut admitted = AdmittedSession {
                        game_session_id: GameSessionId::decode(&id)
                            .map_err(|error| format!("{error:?}"))?,
                        world_id,
                        channel_id,
                        runtime_actor: Some(ExactActorRef::transport_fixture(world_id, channel_id)),
                        first_entry: FirstEntryOutcome::Reconciled,
                        controller: None,
                        item_fence: None,
                        continuity: SessionContinuity::FRESH,
                    };
                    let capabilities = [CAPABILITY_NPC_SERVICE_V1, CAPABILITY_HIRELING_V1];
                    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                        &capabilities.map(|id| OfferedCapability { id, requires: &[] }),
                        &capabilities,
                    )
                    .ok_or("NPC and House capabilities")?;

                    let authority = ReplyAuthority::default();
                    let mut peer = Peer {
                        authority: &authority,
                        stall_second: true,
                        pending_once: false,
                        pended: false,
                        stalled: false,
                    };
                    let deadline = Instant::now() + Duration::from_secs(5);
                    let result = tokio::time::timeout_at(
                        deadline + Duration::from_secs(1),
                        path.join(&mut peer, &authority, admitted, deadline),
                    )
                    .await;
                    assert!(
                        peer.stalled,
                        "the peer must stall while flushing the second reply"
                    );
                    let Ok(Err(end)) = result else {
                        return Err(
                            "replay must disconnect under the original join deadline".into()
                        );
                    };
                    let ConnectionEnd::AdmittedThenDisconnected(mut reconnect) = *end else {
                        return Err("the reconnect must publish its snapshot before replay".into());
                    };
                    // Decision A: a write started before the join deadline may run to its
                    // own stall bound, never further.
                    assert!(
                        Instant::now()
                            <= deadline + REPLY_LIVENESS.interval * REPLY_LIVENESS.missed_limit,
                        "replay outlived the join deadline plus the write stall bound"
                    );
                    assert_eq!(authority.sent.get(), 1);
                    assert_eq!(
                        authority
                            .recovered_npc_reply(admitted.game_session_id)
                            .map(|(command, _)| command),
                        Some(2)
                    );

                    peer.stall_second = false;
                    reconnect.continuity.connection_generation += 1;
                    let deadline = Instant::now() + Duration::from_secs(5);
                    let _ = path.join(&mut peer, &authority, reconnect, deadline).await;
                    assert_eq!(
                        authority.sent.get(),
                        2,
                        "the retained reply must reach the next reconnect"
                    );
                    Ok(())
                })
        })
        .map_err(|error| error.to_string())?
        .join()
        .map_err(|_| "recovered NPC reply test thread panicked".to_owned())?
}

#[test]
fn channel_recovered_npc_reply_respects_join_deadline() -> Result<(), String> {
    assert_reply_deadline(JoinPath::Channel)
}

#[test]
fn house_recovered_npc_reply_respects_join_deadline() -> Result<(), String> {
    assert_reply_deadline(JoinPath::House)
}

/// Write result, elapsed paused time, and whether the write started, pended once and stalled.
type SnapshotPeerOutcome = (Option<io::Result<()>>, Duration, bool, bool, bool);

fn expired_join_snapshot_peer(
    policy: LivenessPolicy,
    stall_second: bool,
    pending_once: bool,
) -> Result<SnapshotPeerOutcome, String> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<_, String> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()
                .map_err(|error| error.to_string())?
                .block_on(async {
                    let authority = ReplyAuthority::default();
                    authority.writing.set(Some(2));
                    let mut peer = Peer {
                        authority: &authority,
                        stall_second,
                        pending_once,
                        pended: false,
                        stalled: false,
                    };
                    let mut started = false;
                    let frames = vec![vec![1]];
                    let deadline = Instant::now() - Duration::from_millis(1);
                    let started_at = Instant::now();
                    let result = crate::durability::with_holder_deadline(deadline, async {
                        write_join_snapshot(
                            &mut peer,
                            crate::gameplay_transport::spell_cooldowns::JoinSnapshotFence::default(
                            ),
                            &frames,
                            &mut started,
                            policy,
                        )
                        .await
                    })
                    .await;
                    Ok((
                        result,
                        started_at.elapsed(),
                        started,
                        peer.pended,
                        peer.stalled,
                    ))
                })
        })
        .map_err(|error| error.to_string())?
        .join()
        .map_err(|_| "expired snapshot peer test thread panicked".to_owned())?
}

#[test]
fn expired_join_snapshot_slow_peer_is_delivered() -> Result<(), String> {
    let (result, elapsed, started, pended, stalled) =
        expired_join_snapshot_peer(IDLE_LIVENESS, false, true)?;
    assert!(matches!(result, Some(Ok(()))));
    assert!(started, "the snapshot write must start");
    assert!(pended, "the peer must return Pending before accepting");
    assert!(!stalled, "the peer must accept after one pending poll");
    assert_eq!(elapsed, Duration::ZERO);
    Ok(())
}

#[test]
fn expired_join_snapshot_stalled_peer_ends_at_stall_bound() -> Result<(), String> {
    let policy = LivenessPolicy {
        interval: Duration::from_millis(7),
        missed_limit: 3,
    };
    let (result, elapsed, started, _, stalled) = expired_join_snapshot_peer(policy, true, false)?;
    assert!(
        matches!(&result, Some(Err(error)) if error.kind() == io::ErrorKind::TimedOut),
        "stalled snapshot must time out"
    );
    assert!(started, "the snapshot write must start");
    assert!(stalled, "the peer must remain stalled");
    let bound = policy.interval * policy.missed_limit;
    assert!(
        elapsed >= bound && elapsed <= bound + Duration::from_millis(1),
        "stalled snapshot ended at {elapsed:?}"
    );
    Ok(())
}

#[derive(Default)]
struct SinkPeer;

impl tokio::io::AsyncWrite for SinkPeer {
    fn poll_write(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[test]
fn join_snapshot_publishes_with_its_final_flush_despite_a_pause() -> Result<(), String> {
    use crate::gameplay_transport::connection::join_recovery::{JOIN_RECOVERY, JoinRecovery};
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()
                .map_err(|error| error.to_string())?
                .block_on(JOIN_RECOVERY.scope(JoinRecovery::default(), async {
                    // One frame: the fence pauses this generation in the poll that completes
                    // the final flush; publication must already be recorded by then. The join
                    // deadline only bounds the wait, so a regression fails instead of hanging.
                    let fence =
                        crate::gameplay_transport::spell_cooldowns::JoinSnapshotFence::pausing_after_write(1);
                    let mut started = false;
                    let result = crate::durability::with_holder_deadline(
                        tokio::time::Instant::now(),
                        write_join_snapshot(
                            &mut SinkPeer,
                            fence,
                            &[vec![1]],
                            &mut started,
                            REPLY_LIVENESS,
                        ),
                    )
                    .await;
                    if !matches!(result, Some(Ok(()))) {
                        return Err(format!("the final flush must complete: {result:?}"));
                    }
                    if !JOIN_RECOVERY.with(JoinRecovery::published) {
                        return Err("a pause after the final flush withheld publication".into());
                    }
                    Ok(())
                }))
        })
        .map_err(|error| error.to_string())?
        .join()
        .map_err(|_| "join snapshot pause test thread panicked".to_owned())?
}
