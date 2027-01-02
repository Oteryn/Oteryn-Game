use super::Case;
use crate::bestiary_postgres_harness::{CHANNEL, Harness, TestResult, WORLD, debug, id};
use crate::durability::DurabilityRoot;
use crate::foundation::{ChannelId, ChannelRuntimeV1, MessageType, WorldId, decode_wire_envelope};
use crate::gameplay_transport::{
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{
        AdmittedSession, ConnectionEnd, ControllerBinding, FirstEntryOutcome,
        FreshAdmissionAuthority, IDLE_LIVENESS, SessionContinuity, serve_admitted,
    },
    last_position::AdmissionPosition,
    tcp_tls::{read_frame, write_frame},
    team_finder_members::SessionTeamFinderView,
};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
    team_finder_members::{self as wire, TeamFinderQuery, TeamFinderResult},
    zones_nologout::{
        CAPABILITY_SERVER_MESSAGE_CATEGORY_V1, STATE_DOMAIN_SERVER_MESSAGES, ServerMessage,
        ServerMessageCategory, decode_server_notification,
    },
};
use tokio::{
    io::{AsyncWriteExt, DuplexStream},
    sync::Mutex,
};

pub(super) struct Peer {
    stream: DuplexStream,
    pub(super) admitted: AdmittedSession,
    next: u64,
    notices: std::collections::VecDeque<ServerMessage>,
}

impl Peer {
    pub(super) fn new(stream: DuplexStream, admitted: AdmittedSession) -> Self {
        Self {
            stream,
            admitted,
            next: admitted.continuity.next_command_id,
            notices: std::collections::VecDeque::new(),
        }
    }

    pub(super) async fn snapshot(&mut self) -> TestResult {
        loop {
            let frame = read_frame(&mut self.stream).await.map_err(|error| {
                format!(
                    "session {:?}, initial snapshot read: {error:?}",
                    self.admitted.game_session_id
                )
            })?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                return Ok(());
            }
        }
    }

    pub(super) async fn command(
        &mut self,
        command_type: u32,
        payload: &[u8],
    ) -> TestResult<(u64, CommandStatus, Vec<u8>)> {
        let id = self.next;
        self.next = self.next.checked_add(1).ok_or("test command id overflow")?;
        let (status, bytes) = self.replay(id, command_type, payload).await?;
        Ok((id, status, bytes))
    }

    pub(super) async fn replay(
        &mut self,
        id: u64,
        command_type: u32,
        payload: &[u8],
    ) -> TestResult<(CommandStatus, Vec<u8>)> {
        write_frame(
            &mut self.stream,
            &encode_client_command(
                self.admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id: id,
                    command_type,
                    payload,
                },
            )
            .map_err(debug)?,
        )
        .await
        .map_err(|error| {
            format!(
                "session {:?}, command {command_type}/{id}, request write: {error:?}",
                self.admitted.game_session_id
            )
        })?;
        loop {
            let frame = read_frame(&mut self.stream).await.map_err(|error| {
                format!(
                    "session {:?}, command {command_type}/{id}, result read: {error:?}",
                    self.admitted.game_session_id
                )
            })?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(result.command_id, id);
                return Ok((result.status, result.payload.to_vec()));
            }
            self.capture_notice(&envelope)?;
        }
    }

    fn capture_notice(&mut self, envelope: &oteryn_protocol_oteryn::WireEnvelopeView<'_>) -> TestResult {
        if envelope.message_type() == MessageType::StateDelta {
            let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload()).map_err(debug)?;
            if delta.domain_id == STATE_DOMAIN_SERVER_MESSAGES {
                let notice = decode_server_notification(delta.payload).map_err(debug)?;
                if notice.category == ServerMessageCategory::TeamFinder {
                    self.notices.push_back(notice.message);
                }
            }
        }
        Ok(())
    }

    pub(super) async fn expect_notice(&mut self, text: &str) -> TestResult {
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                if let Some(message) = self.notices.pop_front() {
                    assert_eq!(message, ServerMessage::StatusText(text.into()));
                    return Ok::<(), Box<dyn std::error::Error>>(());
                }
                let frame = read_frame(&mut self.stream).await?;
                self.capture_notice(&decode_wire_envelope(&frame).map_err(debug)?)?;
            }
        }).await?
    }

    pub(super) async fn action(
        &mut self,
        command_type: u32,
        payload: &[u8],
        expected: CommandStatus,
    ) -> TestResult<u64> {
        let (id, status, bytes) = self.command(command_type, payload).await?;
        assert_eq!(status, expected, "command {command_type}, id {id}");
        assert!(bytes.is_empty());
        Ok(id)
    }

    pub(super) async fn query(&mut self, query: TeamFinderQuery) -> TestResult<TeamFinderResult> {
        let (_, status, payload) = self
            .command(
                wire::COMMAND_TYPE_TEAM_FINDER_QUERY,
                &wire::encode_query(query).map_err(debug)?,
            )
            .await?;
        assert_eq!(status, CommandStatus::Accepted);
        Ok(wire::decode_result(&payload).map_err(debug)?)
    }

    // Only the Lapse case of team_finder_members/cases.rs calls this; f_s14c_refusals.rs
    // includes this file with a stub Lapse case.
    #[allow(dead_code)]
    pub(super) async fn wait_for_probe(&mut self) -> TestResult {
        loop {
            let frame = read_frame(&mut self.stream).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::LivenessProbe {
                let probe = oteryn_protocol_oteryn::decode_liveness_probe(envelope.payload())
                    .map_err(debug)?;
                let ack = oteryn_protocol_oteryn::encode_liveness_ack(
                    self.admitted.continuity.connection_generation,
                    probe,
                    0,
                )
                .map_err(debug)?;
                write_frame(&mut self.stream, &ack).await?;
                return Ok(());
            }
        }
    }

    // Only the LostNotice case of team_finder_members/cases.rs calls this; f_s14c_refusals.rs
    // includes this file with a stub LostNotice case.
    #[allow(dead_code)]
    pub(super) async fn expect_no_more_notices(&mut self) -> TestResult {
        loop {
            let frame = match read_frame(&mut self.stream).await {
                Ok(frame) => frame,
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error.into()),
            };
            self.capture_notice(&decode_wire_envelope(&frame).map_err(debug)?)?;
        }
        assert!(self.notices.is_empty(), "receipt recovery repeated a notice");
        Ok(())
    }

    pub(super) async fn shutdown(&mut self) -> TestResult {
        self.stream.shutdown().await?;
        Ok(())
    }
}

/// Runs one direct owner call as the command loop does: a busy holder parks the
/// attempt and the command budget runs it again.
pub(super) async fn as_command<T>(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut command: impl AsyncFnMut() -> Option<T>,
) -> TestResult<Option<T>> {
    use crate::durability::DurabilityError;
    use crate::gameplay_transport::{AdmissionRetryBudget, detect_parked_command};

    Ok(AdmissionRetryBudget::for_command(owner.root)
        .retry_command_guard(async || {
            detect_parked_command(command())
                .await
                .map_err(|_| DurabilityError::RootNotReady)
        })
        .await?)
}

// Force the background-read/command overlap without sleeps or a larger deadline.
async fn busy_holder<T>(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut command: impl AsyncFnMut() -> Option<T>,
) -> TestResult<T> {
    use crate::durability::DurabilityError;
    use crate::gameplay_transport::{AdmissionRetryBudget, detect_parked_command, fixture_checkout};
    use std::task::Poll;

    let pass = fixture_checkout(owner.root.checkout_semantic_pass())?;
    let budget = AdmissionRetryBudget::for_command(owner.root);
    let mut command = std::pin::pin!(budget.retry_command_guard(async || {
        detect_parked_command(command())
            .await
            .map_err(|_| DurabilityError::RootNotReady)
    }));
    let waiting =
        std::future::poll_fn(|context| Poll::Ready(command.as_mut().poll(context).is_pending()))
            .await;
    assert!(waiting, "a busy holder must wait rather than disconnect");
    pass.run(|_, _| Box::pin(async { Ok(()) })).await?;
    tokio::time::timeout(crate::durability::DB_PASS_DEADLINE, command)
        .await??
        .ok_or_else(|| "command lost the returned holder".into())
}

pub(super) async fn scenario(h: &Harness, case: Case, client: Option<super::TeamClientExercise>) -> TestResult {
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let identities = [(60, 63, 70), (61, 64, 71), (62, 65, 72)];
    let mut currents = Vec::new();
    for (character, account, session) in identities {
        currents.push(
            crate::world_party_runtime_postgres_cases::committed_fresh_player(
                h, character, account, session, now,
            )
            .await?,
        );
    }
    let characters: Vec<_> = currents
        .iter()
        .map(|current| *current.current_character_lease().character_id().as_bytes())
        .collect();
    let seal = h.recovery.seal_current().map_err(debug)?;
    let recovery = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let channel = ChannelId::decode(&id(CHANNEL)).map_err(debug)?;
    let room = crate::content::qualify_native_entry_room(world).map_err(debug)?;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        h.node.fact().node_id(),
        h.node.fact().registration_revision(),
        1,
        1,
        "runtime-scope-assignment:1",
        5,
        ChannelContentPin::test(world),
    )
    .map_err(debug)?;
    let mut admitted = Vec::new();
    for (index, current) in currents.iter().enumerate() {
        let session = current.current_game_session_id();
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        admitted.push(AdmittedSession {
            game_session_id: session,
            world_id: world,
            channel_id: channel,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: Some(ControllerBinding {
                transport: current.current_transport().ok_or("fresh controller")?,
                account_id: id(identities[index].1),
            }),
            continuity: SessionContinuity::FRESH,
            item_fence: crate::gameplay_transport::item_fence_of(*current),
        });
    }
    let content = crate::world_runtime::ReferenceContentGeneration::from_content(room.door())
        .map_err(debug)?;
    let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
        currents[0].current_runtime_scope(),
        currents[0].current_scope_generation(),
        content,
    );
    let door = Mutex::new(
        crate::world_runtime::bind_native_entry_door(
            room.door(),
            &door_fence,
            currents[0].current_runtime_scope(),
            currents[0].current_scope_generation(),
        )
        .map_err(debug)?,
    );
    let descriptor = crate::native_admission_source::descriptor::ProducerDescriptor::new(
        "platform-test".into(), ("127.0.0.1".into(), 1), "source.test".into(), "source.test".into(),
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/ca.der").to_vec())],
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client.der").to_vec())],
        rustls::pki_types::PrivateKeyDer::try_from(include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client-key.der").to_vec())?,
    ).map_err(debug)?;
    let evidence = crate::gameplay_transport::fresh_evidence::FreshEvidenceSource::new(descriptor);
    let spells = crate::spell::cast::v1_spell_book().map_err(debug)?;
    let achievements =
        crate::achievement_catalogue::AchievementCatalogue::embedded().map_err(debug)?;
    let charms =
        crate::content::charm_source::CanonicalCharmCatalogue::embedded().map_err(debug)?;
    let runtime = Mutex::new(runtime);
    // full_world_e2e uses this qualified generation to align the native training
    // formula with the bootstrap fixture's durable content-1 interpretation.
    let (controller, _pin) =
        super::super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("active native content")?;
    let [leader, applicant, other] = identities.map(|(_, account, _)| id(account));
    let (premium, expire) = super::super::team_finder_premium_fixtures::with_expiry(
        &h.root,
        leader,
        &[applicant, other],
    );
    let mut owner = crate::gameplay_transport::composed_test_owner::ComposedTestOwner {
        root: &h.root, character: &recovery, holder: &h.node, evidence: &evidence,
        world_id: world, channel_id: channel,
        required_capabilities: crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
            &[], currents[0].current_runtime_scope(), 1, "policy-1",
            crate::gameplay_transport::world_required_capabilities::offered_for_scope(false, None),
        ).map_err(debug)?,
        runtime: &runtime, door: &door, spells: &spells, achievements: &achievements,
        imported_charms: &charms, room: &room,
    }.build();
    owner.active_generation = Some(active);
    owner.premium_coordinator = Some(&premium);
    let mut supported = vec![6, 7, 21, 42, 200, 232];
    if matches!(case, Case::Notices | Case::LostNotice) {
        supported.extend([92, CAPABILITY_SERVER_MESSAGE_CATEGORY_V1]);
    }
    for (session, (_, account, _)) in admitted.iter_mut().zip(identities) {
        owner.admit_premium(id(account), session.game_session_id);
        assert!(
            owner
                .session_premium_gate(session.game_session_id)
                .await
                .premium_current()
        );
        session.continuity.selected_capabilities = SelectedCapabilities::select(
            // As in the existing S14a fixture, the synthetic entry room has no
            // bundled map. Inject the actual bundle offer into admitted sessions.
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &supported,
        )
        .filter(|selected| selected.contains(wire::CAPABILITY_TEAM_FINDER_MEMBERS_V1))
        .ok_or("bundle-world Team Finder offer")?;
        // Native admission initializes the source progression policy and its
        // displayed level; synthetic revisions cannot qualify a real logout.
        owner.admit_progression_session(session).await;
        owner.admit_loop_training(session).await;
        assert_eq!(session.first_entry, FirstEntryOutcome::Positioned);
        assert!(
            owner.progression_binding(session.game_session_id).is_some(),
            "native progression binding"
        );
        let fence = owner
            .current_quest_fence(session.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("initialized gameplay fence")?;
        assert!(owner.track_restored(
            session.game_session_id,
            session.runtime_actor.ok_or("actor")?,
            &AdmissionPosition::FirstLogin,
            fence,
        ));
    }
    if let Some(exercise) = client {
        return exercise(h, &owner, [admitted[0], admitted[1], admitted[2]]).await;
    }
    if case == Case::Cancel {
        // A concurrent owner work item owns the Root lane. A cold bootstrap
        // must queue before touching its holder. Cancel this probe while queued
        // so all three real connections below still exercise cold startup.
        let _lane = owner
            .spell_lane
            .acquire()
            .await
            .map_err(|_| "probe lane unresolved")?;
        assert!(h.root.is_ready());
        let mut probe = admitted[2];
        let mut preparing = std::pin::pin!(owner.prepare_quest_callback_resume(&mut probe));
        let pending = std::future::poll_fn(|cx| {
            std::task::Poll::Ready(preparing.as_mut().poll(cx).is_pending())
        })
        .await;
        assert!(pending, "cold bootstrap must wait for the owner lane");
        assert!(
            h.root.is_ready(),
            "cold bootstrap borrowed the Root outside the owner lane"
        );
    }
    if case == Case::Logout {
        // Exercise both Team Finder dispatch owners against a known busy holder;
        // the persistent wire scenario below still proves logout and relog.
        let admitted = admitted[2];
        let mut view = SessionTeamFinderView::default();
        let query = wire::encode_query(TeamFinderQuery::Browse { after: None }).map_err(debug)?;
        let (accepted, bytes) = busy_holder(
            &owner,
            async || {
                owner
                    .team_finder_members_command(
                        admitted,
                        100,
                        wire::COMMAND_TYPE_TEAM_FINDER_QUERY,
                        &query,
                        &mut view,
                    )
                    .await
            },
        )
        .await?;
        assert!(accepted);
        assert_eq!(
            wire::decode_result(&bytes).map_err(debug)?,
            TeamFinderResult::Browse {
                listings: Vec::new(),
                next: None,
            }
        );
        assert!(
            busy_holder(
                &owner,
                async || {
                    owner
                        .team_finder_leader(admitted, 101, Some(super::cases::LISTING))
                        .await
                },
            )
            .await?
        );
        assert_eq!(h.count("game_team_finder_active_listings").await?, 1);
        assert!(busy_holder(&owner, async || {
            owner.team_finder_leader(admitted, 102, None).await
        }).await?);
        assert_eq!(h.count("game_team_finder_leader_listings").await?, 0);
    }
    if case == Case::WaitForLane {
        let leader = admitted[0];
        let lane = owner.spell_lane_permit().await.map_err(debug)?;
        let mut view = SessionTeamFinderView::default();
        let query = wire::encode_query(TeamFinderQuery::Browse { after: None }).map_err(debug)?;
        // Both commands use one holder after the lane is free, so the later one
        // may find it busy. Until then neither attempt may end: a refused one
        // would also look pending while it waits to run again.
        let ended = std::cell::Cell::new(0);
        let mut publish = std::pin::pin!(as_command(&owner, async || {
            let reply = owner
                .team_finder_leader(leader, 100, Some(super::cases::LISTING))
                .await;
            ended.set(ended.get() + 1);
            reply
        }));
        let mut browse = std::pin::pin!(as_command(&owner, async || {
            let reply = owner
                .team_finder_members_command(
                    leader,
                    101,
                    wire::COMMAND_TYPE_TEAM_FINDER_QUERY,
                    &query,
                    &mut view,
                )
                .await;
            ended.set(ended.get() + 1);
            reply
        }));
        std::future::poll_fn(|cx| {
            assert!(publish.as_mut().poll(cx).is_pending());
            assert!(browse.as_mut().poll(cx).is_pending());
            assert_eq!(ended.get(), 0, "both commands wait for the lane");
            std::task::Poll::Ready(())
        })
        .await;
        expire(id(identities[0].1));
        assert!(
            !owner
                .session_premium_gate(leader.game_session_id)
                .await
                .premium_current()
        );
        drop(lane);
        let (publish, browse) = tokio::join!(publish, browse);
        assert_eq!(
            (
                publish?,
                browse?,
                h.count("game_team_finder_active_listings").await?
            ),
            (Some(false), Some((false, Vec::new())), 0),
        );
        return Ok(());
    }
    let (mut server0, client0) = tokio::io::duplex(65_536);
    let (mut server1, client1) = tokio::io::duplex(65_536);
    let (mut server2, client2) = tokio::io::duplex(65_536);
    let owner_ref = &owner;
    let (first, second, third) = (admitted[0], admitted[1], admitted[2]);
    let serve0 = async move { serve_admitted(&mut server0, first, owner_ref, IDLE_LIVENESS).await };
    // All three peers share one fixture holder. Complete each cold snapshot
    // before bringing up the next connection, then keep all peers connected.
    let (start1, wait1) = tokio::sync::oneshot::channel();
    let (start2, wait2) = tokio::sync::oneshot::channel();
    let (lost_tx, lost_rx) = tokio::sync::oneshot::channel();
    let serve1 = async move {
        let _ = wait1.await;
        let serve = serve_admitted(&mut server1, second, owner_ref, IDLE_LIVENESS);
        let end = if case == Case::LostNotice {
            // The member's browse query is command 1; its join request is command 2.
            crate::gameplay_transport::team_finder_leader::STALL_TEAM_FINDER_COMMIT
                .scope(2, serve)
                .await
        } else {
            serve.await
        };
        // Close the member stream before recovery so its pending command ends.
        drop(server1);
        if let ConnectionEnd::AdmittedThenDisconnected(lost) = &end {
            let _ = lost_tx.send(*lost);
        }
        end
    };
    let serve2 = async move {
        let _ = wait2.await;
        serve_admitted(&mut server2, third, owner_ref, IDLE_LIVENESS).await
    };
    let peers = [
        Peer::new(client0, admitted[0]),
        Peer::new(client1, admitted[1]),
        Peer::new(client2, admitted[2]),
    ];
    // The listener gives each connection its own holder owner. On one shared owner, the spell lane
    // of one peer refuses every holder retry of the others (`holder_wait_forbidden`).
    let serve0 = DurabilityRoot::with_holder_owner(serve0);
    let serve1 = DurabilityRoot::with_holder_owner(serve1);
    let serve2 = DurabilityRoot::with_holder_owner(serve2);
    let serving =
        super::super::fixture::join_two(super::super::fixture::join_two(serve0, serve1), serve2);
    let driving = DurabilityRoot::with_holder_owner(async {
        let mut peers = peers;
        peers[0].snapshot().await?;
        start1.send(()).map_err(|_| "member connection closed before startup")?;
        peers[1].snapshot().await?;
        start2.send(()).map_err(|_| "third connection closed before startup")?;
        peers[2].snapshot().await?;
        if case == Case::Lapse {
            super::cases::lapse(h, &owner, || expire(leader), peers).await
        } else if case == Case::LostNotice {
            super::cases::drive_lost_notice(h, &owner, &characters, peers, lost_rx).await
        } else {
            super::cases::drive(h, &owner, &characters, case, peers, || expire(applicant)).await
        }
    });
    let (ends, result) = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        super::super::fixture::join_two(serving, driving),
    )
    .await
    .map_err(|error| format!("case {case:?}, initial connections deadline: {error}"))?;
    result.map_err(|error| format!("case {case:?}, driver: {error}; connection ends: {ends:?}"))?;
    let ((end0, end1), end2) = ends;
    if case == Case::Logout {
        assert!(
            matches!(end0, ConnectionEnd::AdmittedThenLoggedOut(_)),
            "{end0:?}"
        );
    } else {
        assert!(
            matches!(end0, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end0:?}"
        );
    }
    assert!(
        matches!(end1, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end1:?}"
    );
    assert!(
        matches!(end2, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end2:?}"
    );
    if case == Case::Logout {
        eprintln!("S14BC tf_logout stage=successor_admission");
        super::relog::check(h, &owner, admitted[0], characters[0], id(identities[0].1))
            .await
            .map_err(|error| format!("case Logout, successor admission/relog: {error}"))?;
    }
    Ok(())
}
