//! ZONES-NOLOGOUT-1: retained bundle flags through the composed logout owner and real router.
use super::autowalk_fixtures::{at, place, read, send};
use super::fixture::{Harness, debug, id, join_two, run};
use super::{Dependencies, TestResult, prepare_current_session, track};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    prime_player_status_clock, serve_admitted,
};
use oteryn_protocol_oteryn::logout::{LogoutResult, decode_logout_result};
use oteryn_protocol_oteryn::tutorial_notices::{TutorialNotice, decode_tutorial_notice};
use oteryn_protocol_oteryn::{
    GameSessionId, MessageType, decode_command_result, decode_snapshot_chunk, decode_state_delta,
    decode_wire_envelope, world_spatial_entities::EntityRef, zones_nologout::PlayerPresence,
};
use tokio::io::AsyncWriteExt;

#[test]
fn news_9019_hive_style_underground_nologout_reaches_real_dispatch_postgres() -> TestResult {
    // The composed dispatch future needs the same stack as neighboring wire scenarios.
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "nologout e2e panicked")?
        .map_err(Into::into)
}

fn scenario() -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "nologout", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let (bytes, mut pins) = crate::map::boot::tests::bundle();
        let mut data = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
        data.manifest.palette[0].key = "oteryn:terrain.tibia.i100".into();
        data.sectors[0].tiles[0]
            .items
            .push(oteryn_world_bundle::sector::Item {
                palette: 4,
                depth: 0,
                attrs: Default::default(),
            });
        data.sectors[0].tiles[0].flags = 8 | 1; // NOLOGOUT also applies inside PZ.
        data.sectors[0].tiles[1].flags = 1; // PZ permits logout during a fight.
        // Movable items must not hide the protection zone either.
        data.sectors[0].tiles[1]
            .items
            .push(oteryn_world_bundle::sector::Item {
                palette: 4,
                depth: 0,
                attrs: Default::default(),
            });
        let bytes = oteryn_world_bundle::writer::write(&data.manifest, &data.sectors, &data.spawns)
            .map_err(debug)?;
        pins.digest = oteryn_world_bundle::bundle::read(&bytes)
            .map_err(debug)?
            .digest;
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let world = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: crate::map::overlay::TilePos {
                    x: 1,
                    y: 0,
                    floor: -7,
                },
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| match key {
                "item:box" => Some(crate::map::facts::ItemDefinition {
                    reference: std::num::NonZeroU32::new(1)?,
                    solid: Some(true),
                    pickupable: false,
                    blocks_projectile: true,
                    door: false,
                }),
                "item:coin" => Some(crate::map::facts::ItemDefinition {
                    reference: std::num::NonZeroU32::new(2)?,
                    solid: Some(false),
                    pickupable: true,
                    blocks_projectile: false,
                    door: false,
                }),
                _ => None,
            },
        )
        .map_err(debug)?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let deps = Dependencies::with_content(
            ChannelContentPin::from_activation(
                deps.admitted.world_id,
                1,
                [0x52; 32],
                [2; 32],
                world.frame_binding_digest(deps.admitted.world_id),
                world.map_revision_digest(),
                (1, 0, 7),
            ),
            deps.room,
            deps.spells,
        )?;
        assert_ne!(
            cells.scope().generation_digest,
            deps.runtime
                .lock()
                .await
                .content_pin()
                .server_artifact_digest()
        );
        // A loose coin makes spell semantics unknown without hiding the zone flags.
        for x in [1, 2] {
            assert!(
                cells
                    .spell_tiles()
                    .lookup(cells.scope(), crate::content::LogicalCell { x, y: 0, z: 7 })
                    .is_err()
            );
        }
        let mut owner = deps.owner(&h, &authority);
        owner.movement_cells = (&cells).into();
        owner.server_motd = "Welcome to Oteryn!";
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_pinned_test_position(deps.actor, at(1, 0))
            .map_err(debug)?;
        track(&owner, &deps)?;
        deps.bind_current_lease(&owner).await?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        prime_player_status_clock(&owner, admitted);
        let observer_session = GameSessionId::decode(&id(110)).map_err(debug)?;
        let observer = {
            let mut runtime = deps.runtime.lock().await;
            let reserved = runtime
                .reserve_fresh_session(observer_session)
                .map_err(debug)?;
            let observer = runtime.commit_fresh_session(reserved).map_err(debug)?;
            runtime
                .initialize_pinned_test_position(observer, at(7, 0))
                .map_err(debug)?;
            observer
        };
        let status = owner
            .player_status(
                crate::gameplay_transport::connection::AdmittedSession {
                    runtime_actor: Some(observer),
                    game_session_id: observer_session,
                    ..admitted
                },
                EntityRef {
                    identity: deps.actor.placement_identity(),
                    generation: deps.actor.actor_local_generation(),
                },
            )
            .await
            .ok_or("visible status on the pinned NOLOGOUT tile")?;
        assert_eq!(status.presence, PlayerPresence::Online);
        assert!(status.no_logout);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[21, 92])
                .ok_or("selection")?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let flow = async {
            let mut motds = 0;
            loop {
                let frame = read(&mut client).await?;
                let envelope = decode_wire_envelope(&frame)?;
                if envelope.message_type() == MessageType::SnapshotChunk {
                    for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                        if domain.domain_id == 57 {
                            assert_eq!(
                                decode_tutorial_notice(domain.payload).map_err(debug)?,
                                TutorialNotice::StatusText("Welcome to Oteryn!".into())
                            );
                            motds += 1;
                        }
                    }
                }
                if envelope.message_type() == MessageType::SnapshotCommit {
                    break;
                }
            }
            assert_eq!(motds, 1);
            // A hit cannot supersede NOLOGOUT's earlier refusal, even in a protection zone.
            {
                let runtime = owner.runtime.lock().await;
                owner.states.attack.lock().await.record_hit_taken(
                    &runtime,
                    deps.actor,
                    admitted.game_session_id,
                    owner.owner_now(),
                );
            }
            send(&mut client, 1, 23, &[]).await?;
            let mut refused = false;
            loop {
                let frame = read(&mut client).await?;
                let envelope = decode_wire_envelope(&frame)?;
                match envelope.message_type() {
                    MessageType::CommandResult => {
                        let result = decode_command_result(envelope.payload())?;
                        assert_eq!(result.status, crate::foundation::CommandStatus::Rejected);
                        assert_eq!(
                            decode_logout_result(result.payload).map_err(debug)?,
                            LogoutResult::Busy
                        );
                        refused = true;
                    }
                    MessageType::StateDelta => {
                        let delta = decode_state_delta(envelope.payload())?;
                        if delta.domain_id == 57 {
                            assert!(refused, "result precedes its refusal message");
                            assert_eq!((delta.base_revision, delta.new_revision), (0, 1));
                            assert_eq!(
                                decode_tutorial_notice(delta.payload).map_err(debug)?,
                                TutorialNotice::StatusText("You can not logout here.".into())
                            );
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let state =
                crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                    .current_session(admitted.game_session_id)
                    .await
                    .map_err(debug)?;
            assert_eq!(
                state.session_state(),
                crate::foundation::GameSessionState::Active
            );
            let saves: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_character_last_positions")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(saves, 0);
            place(&owner, admitted, at(3, 0)).await?;
            // The live fight deadline still blocks outside PZ.
            send(&mut client, 2, 23, &[]).await?;
            let mut in_fight = false;
            loop {
                let frame = read(&mut client).await?;
                let envelope = decode_wire_envelope(&frame)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload())?;
                    assert!(matches!(
                        decode_logout_result(result.payload).map_err(debug)?,
                        LogoutResult::InFight { .. }
                    ));
                    in_fight = true;
                }
                if envelope.message_type() == MessageType::StateDelta {
                    let delta = decode_state_delta(envelope.payload())?;
                    if delta.domain_id == 57 {
                        assert!(in_fight, "result precedes its fight message");
                        assert_eq!((delta.base_revision, delta.new_revision), (1, 2));
                        assert_eq!(
                            decode_tutorial_notice(delta.payload).map_err(debug)?,
                            TutorialNotice::StatusText(
                                "You may not logout during or immediately after a fight!".into()
                            )
                        );
                        break;
                    }
                }
            }
            // A qualified PZ keeps the already-existing fight exception.
            place(&owner, admitted, at(2, 0)).await?;
            send(&mut client, 3, 23, &[]).await?;
            loop {
                let frame = read(&mut client).await?;
                let envelope = decode_wire_envelope(&frame)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload())?;
                    assert_eq!(result.command_id, 3);
                    assert_eq!(
                        decode_logout_result(result.payload).map_err(debug)?,
                        LogoutResult::Accepted
                    );
                    break;
                }
            }
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (end, result) = join_two(
            serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS),
            flow,
        )
        .await;
        result?;
        assert!(matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)));
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

mod refused_logout {
    use super::*;
    use crate::durability::item_transfer::CurrentCharacterItemFence;
    use crate::foundation::{
        CommandStatus, ConnectionGeneration, FoundationProtocolError, RuntimeScopeRefV1,
        ScopeOwnershipGeneration,
    };
    use crate::gameplay_transport::activity_runtime::ActivityConnectionSwitch;
    use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
    use crate::gameplay_transport::connection::MAX_FRAMES_HELD_BEHIND_A_BUFFERED_STEP;
    use crate::gameplay_transport::connection::{
        AdmissionRefusal, AdmittedSession, FreshAdmissionAttempt, LogoutReply, StepOutcome,
    };
    use crate::gameplay_transport::{
        ReceiptOutcome, SessionContinuity, session_ingress::SessionCommands,
    };
    use oteryn_protocol_oteryn::activity_scope::{
        ActivityScope, ActivityScopeSnapshot, encode_activity_scope,
    };
    use oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1;
    use oteryn_protocol_oteryn::house_transfer::{
        CAPABILITY_HOUSE_TRANSFER_V1, COMMAND_TYPE_HOUSE_TRANSFER,
    };
    use oteryn_protocol_oteryn::logout::{CAPABILITY_LOGOUT_V1, COMMAND_TYPE_LOGOUT_INTENT};
    use oteryn_protocol_oteryn::world_spatial::{
        ActorPosition, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition,
        WorldSpatialObservation, encode_step_intent,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, encode_client_command, encode_client_command_for_session,
    };
    use std::{
        cell::Cell,
        io,
        pin::Pin,
        task::{Context, Poll},
        time::Duration,
    };
    use tokio::{
        io::{AsyncRead, DuplexStream, ReadBuf, ReadHalf},
        sync::{Notify, futures::Notified},
    };

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Extra {
        Retained,
        Pending,
        OldSession,
        Second,
        /// L2: an unbound logout after a same-socket House handoff.
        Unbound,
        /// L2: a full held window of stale-session logouts, then a retained retry.
        StaleFlood,
    }

    struct Owner {
        destination: AdmittedSession,
        house: bool,
        /// The Channel destination of a House exit, when the case leaves the House.
        exit: Option<AdmittedSession>,
        commands: SessionCommands,
        logout_calls: Cell<usize>,
        moves: Cell<usize>,
        started: Notify,
        release: Notify,
        submitted: Cell<bool>,
        second_step: Notify,
        read_bytes: Cell<usize>,
        retry_offset: Cell<Option<usize>>,
        retry_waited: Cell<bool>,
    }

    fn observation() -> WorldSpatialObservation {
        WorldSpatialObservation {
            content_generation: [1; 32],
            actor_position: ActorPosition {
                x: 100,
                y: 100,
                floor: 7,
            },
        }
    }

    impl FreshAdmissionAuthority for Owner {
        fn session_commands(&self) -> Option<&SessionCommands> {
            Some(&self.commands)
        }

        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Rejected)
        }

        async fn observe(
            &self,
            _: crate::foundation::ExactActorRef,
        ) -> Option<WorldSpatialObservation> {
            Some(observation())
        }

        async fn house_scope_ack(&self, _: AdmittedSession) -> Result<Option<(u64, Vec<u8>)>, ()> {
            Ok(Some((1, vec![1])))
        }

        async fn house_transfer(
            &self,
            admitted: AdmittedSession,
            _: u64,
            _: &[u8],
        ) -> crate::gameplay_transport::house_transfer::TransferResult {
            assert!(self.house);
            if let Some(exit) = self.exit
                && admitted.game_session_id == self.destination.game_session_id
            {
                return ReceiptOutcome::Committed((Some(exit), vec![1]));
            }
            ReceiptOutcome::Committed((Some(self.destination), vec![1]))
        }

        async fn pending_activity_switch(
            &self,
            source: AdmittedSession,
        ) -> Result<Option<ActivityConnectionSwitch>, ()> {
            if self.house || source.game_session_id == self.destination.game_session_id {
                return Ok(None);
            }
            let destination = self.destination;
            let payload = encode_activity_scope(&ActivityScopeSnapshot {
                handoff: id(64),
                source_session: *source.game_session_id.as_bytes(),
                session: *destination.game_session_id.as_bytes(),
                scope: ActivityScope::Channel {
                    world: *destination.world_id.as_bytes(),
                    channel: *destination.channel_id.as_bytes(),
                },
                scope_generation: 1,
                connection_generation: 1,
                lease_generation: 2,
                requires_ack: false,
                selection: destination
                    .continuity
                    .selected_capabilities
                    .as_slice()
                    .to_vec(),
            })
            .map_err(|_| ())?;
            Ok(Some(ActivityConnectionSwitch {
                source,
                destination,
                payload,
                movement_effect_start: None,
            }))
        }

        async fn paced_step(
            &self,
            _: crate::foundation::ExactActorRef,
            _: GameSessionId,
            _: StepDirection,
        ) -> (StepOutcome, Option<Duration>) {
            self.moves.set(self.moves.get() + 1);
            if self.moves.get() == 2 {
                self.second_step.notify_one();
            }
            let mut moved_to = observation();
            moved_to.actor_position.x += self.moves.get() as i32;
            (
                StepOutcome {
                    disposition: StepDisposition::Moved,
                    moved_to: Some(moved_to),
                },
                Some(Duration::from_millis(450)),
            )
        }

        async fn logout(&self, admitted: AdmittedSession) -> LogoutReply {
            assert_eq!(
                admitted.game_session_id,
                self.exit.unwrap_or(self.destination).game_session_id
            );
            self.logout_calls.set(self.logout_calls.get() + 1);
            self.started.notify_one();
            self.release.notified().await;
            LogoutReply::Result(LogoutResult::Busy)
        }
    }

    struct LogoutRead<'a> {
        reader: ReadHalf<DuplexStream>,
        owner: &'a Owner,
        second_step: Pin<Box<Notified<'a>>>,
    }

    impl AsyncRead for LogoutRead<'_> {
        fn poll_read(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            let read_bytes = self.owner.read_bytes.get();
            if self.owner.retry_offset.get() == Some(read_bytes) {
                // FrameReader polls each prefix and body separately. The retry is
                // already in the pipe, but becomes readable when STEP 2 executes.
                if self.second_step.as_mut().poll(cx).is_pending() {
                    self.owner.retry_waited.set(true);
                    return Poll::Pending;
                }
                self.owner.retry_offset.set(None);
            }
            let filled = buf.filled().len();
            let read = Pin::new(&mut self.reader).poll_read(cx, buf);
            self.owner
                .read_bytes
                .set(read_bytes + (buf.filled().len() - filled));
            // DuplexStream can yield with unread bytes when its task budget runs out.
            if read.is_pending()
                && tokio::task::coop::has_budget_remaining()
                && self.owner.logout_calls.get() != 0
                && self.owner.submitted.get()
            {
                self.owner.release.notify_one();
            }
            read
        }
    }

    async fn scenario(house: bool, exit: bool, preheld: bool, extra: Extra) -> TestResult {
        use CommandStatus::{Accepted, DuplicateReplay, Rejected};
        let world_id = crate::foundation::WorldId::decode(&id(61)).map_err(debug)?;
        let channel_id = crate::foundation::ChannelId::decode(&id(62)).map_err(debug)?;
        let selected = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[
                CAPABILITY_LOGOUT_V1,
                CAPABILITY_HOUSE_TRANSFER_V1,
                CAPABILITY_BOSS_ENCOUNTER_V1,
            ],
        )
        .ok_or("logout capabilities")?;
        let source = AdmittedSession {
            game_session_id: GameSessionId::decode(&id(65)).map_err(debug)?,
            world_id,
            channel_id,
            runtime_actor: Some(crate::foundation::ExactActorRef::transport_fixture(
                world_id, channel_id,
            )),
            first_entry: FirstEntryOutcome::Positioned,
            controller: None,
            continuity: SessionContinuity {
                selected_capabilities: selected,
                ..SessionContinuity::FRESH
            },
            item_fence: None,
        };
        let game_session_id = GameSessionId::decode(&id(66)).map_err(debug)?;
        let owner = Owner {
            destination: AdmittedSession {
                game_session_id,
                item_fence: if house {
                    Some(CurrentCharacterItemFence {
                        character_id: crate::domain::CharacterId::from_bytes(id(67))
                            .map_err(debug)?,
                        game_session_id,
                        connection_generation: ConnectionGeneration::new(1).map_err(debug)?,
                        character_lease_generation: 2,
                        runtime_scope: RuntimeScopeRefV1::instance(world_id, id(68))
                            .map_err(debug)?,
                        scope_ownership_generation: ScopeOwnershipGeneration::new(1)
                            .map_err(debug)?,
                    })
                } else {
                    None
                },
                ..source
            },
            house,
            exit: if exit {
                Some(AdmittedSession {
                    game_session_id: GameSessionId::decode(&id(69)).map_err(debug)?,
                    item_fence: None,
                    ..source
                })
            } else {
                None
            },
            commands: SessionCommands::default(),
            logout_calls: Cell::new(0),
            moves: Cell::new(0),
            started: Notify::new(),
            release: Notify::new(),
            submitted: Cell::new(false),
            second_step: Notify::new(),
            read_bytes: Cell::new(0),
            retry_offset: Cell::new(None),
            retry_waited: Cell::new(false),
        };
        // Give the peer room to submit the whole flood in one write.
        let (server, mut client) = tokio::io::duplex(1 << 16);
        let (reader, writer) = tokio::io::split(server);
        let mut server = tokio::io::join(
            LogoutRead {
                reader,
                owner: &owner,
                second_step: Box::pin(owner.second_step.notified()),
            },
            writer,
        );
        let step = encode_step_intent(StepDirection::East);
        let current = owner
            .exit
            .map_or(game_session_id, |exit| exit.game_session_id);
        let destination_frame = |command_id, command_type, payload| {
            encode_client_command_for_session(
                1,
                &ClientCommandValue {
                    command_id,
                    command_type,
                    payload,
                },
                current.as_bytes(),
            )
        };
        let step_frame = |id| destination_frame(id, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, &step);
        let logout_frame = |id| destination_frame(id, COMMAND_TYPE_LOGOUT_INTENT, &[]);
        let owner = &owner;
        let peer = async move {
            let mut snapshots = 0;
            while snapshots < if house && !exit { 2 } else { 3 } {
                let frame = read(&mut client).await?;
                if decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit {
                    snapshots += 1;
                    if house && snapshots == 1 {
                        send(
                            &mut client,
                            1,
                            COMMAND_TYPE_HOUSE_TRANSFER,
                            &[0x12, 1, b'h'],
                        )
                        .await?;
                        let reply = read(&mut client).await?;
                        let envelope = decode_wire_envelope(&reply)?;
                        assert_eq!(envelope.message_type(), MessageType::CommandResult);
                        assert_eq!(decode_command_result(envelope.payload())?.status, Accepted);
                    }
                    if exit && snapshots == 2 {
                        // Leave the House: command 1 of the House namespace, bound to it.
                        crate::gameplay_transport::tcp_tls::write_frame(
                            &mut client,
                            &encode_client_command_for_session(
                                1,
                                &ClientCommandValue {
                                    command_id: 1,
                                    command_type: COMMAND_TYPE_HOUSE_TRANSFER,
                                    payload: &[0x12, 1, b'h'],
                                },
                                game_session_id.as_bytes(),
                            )?,
                        )
                        .await?;
                        loop {
                            let reply = read(&mut client).await?;
                            let envelope = decode_wire_envelope(&reply)?;
                            if envelope.message_type() == MessageType::CommandResult {
                                assert_eq!(
                                    decode_command_result(envelope.payload())?.status,
                                    Accepted
                                );
                                break;
                            }
                        }
                    }
                }
            }
            let logout = if preheld { 3 } else { 2 };
            let stale_logout = || {
                encode_client_command_for_session(
                    1,
                    &ClientCommandValue {
                        command_id: logout + 1,
                        command_type: COMMAND_TYPE_LOGOUT_INTENT,
                        payload: &[],
                    },
                    source.game_session_id.as_bytes(),
                )
            };
            let retained = matches!(extra, Extra::Retained | Extra::StaleFlood);
            let extra_frames = match extra {
                Extra::Retained => Vec::new(),
                Extra::Pending => vec![logout_frame(logout)?],
                Extra::OldSession => vec![stale_logout()?],
                Extra::Second => vec![logout_frame(logout + 1)?],
                Extra::Unbound => vec![encode_client_command(
                    1,
                    &ClientCommandValue {
                        command_id: logout + 1,
                        command_type: COMMAND_TYPE_LOGOUT_INTENT,
                        payload: &[],
                    },
                )?],
                Extra::StaleFlood => (0..MAX_FRAMES_HELD_BEHIND_A_BUFFERED_STEP)
                    .map(|_| stale_logout())
                    .collect::<Result<Vec<_>, _>>()?,
            };
            let mut batch = Vec::new();
            crate::gameplay_transport::tcp_tls::write_frame(&mut batch, &step_frame(1)?).await?;
            if preheld {
                crate::gameplay_transport::tcp_tls::write_frame(&mut batch, &step_frame(2)?)
                    .await?;
            }
            crate::gameplay_transport::tcp_tls::write_frame(&mut batch, &logout_frame(logout)?)
                .await?;
            if !preheld {
                client.write_all(&batch).await?;
                batch.clear();
                owner.started.notified().await;
            }
            for frame in &extra_frames {
                crate::gameplay_transport::tcp_tls::write_frame(&mut batch, frame).await?;
            }
            if retained {
                if preheld {
                    owner
                        .retry_offset
                        .set(Some(owner.read_bytes.get() + batch.len()));
                }
                crate::gameplay_transport::tcp_tls::write_frame(
                    &mut batch,
                    &step_frame(logout - 1)?,
                )
                .await?;
            }
            if !preheld && extra != Extra::Second {
                crate::gameplay_transport::tcp_tls::write_frame(
                    &mut batch,
                    &step_frame(logout + 1)?,
                )
                .await?;
            }
            client.write_all(&batch).await?;
            if preheld {
                assert_eq!(owner.logout_calls.get(), 0);
            }
            owner.submitted.set(true);
            let mut expected = vec![(1, Accepted)];
            if preheld {
                expected.push((2, Accepted));
            }
            if retained {
                expected.push((logout - 1, DuplicateReplay));
            }
            expected.push((logout, Rejected));
            if extra != Extra::Second {
                expected.push((logout + 1, Accepted));
            }
            let mut sequence = 0;
            for (command, status) in expected {
                loop {
                    let frame = read(&mut client).await?;
                    let envelope = decode_wire_envelope(&frame)?;
                    assert_ne!(
                        envelope.message_type(),
                        MessageType::ProtocolError,
                        "unexpected protocol error"
                    );
                    if envelope.message_type() != MessageType::CommandResult {
                        continue;
                    }
                    let result = decode_command_result(envelope.payload())?;
                    assert_eq!((result.command_id, result.status), (command, status));
                    assert!(envelope.server_sequence() > sequence);
                    sequence = envelope.server_sequence();
                    if command == logout {
                        assert_eq!(
                            decode_logout_result(result.payload).map_err(debug)?,
                            LogoutResult::Busy
                        );
                        if preheld && extra != Extra::Second {
                            crate::gameplay_transport::tcp_tls::write_frame(
                                &mut client,
                                &step_frame(logout + 1)?,
                            )
                            .await?;
                        }
                    }
                    break;
                }
            }
            if extra == Extra::Second {
                let frame = read(&mut client).await?;
                let envelope = decode_wire_envelope(&frame)?;
                assert_eq!(envelope.message_type(), MessageType::ProtocolError);
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (end, outcome) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(
                async {
                    let end = serve_admitted(&mut server, source, owner, IDLE_LIVENESS).await;
                    drop(server);
                    end
                },
                peer
            )
        })
        .await?;
        outcome?;
        if extra == Extra::Second {
            assert!(matches!(
                end,
                ConnectionEnd::AdmittedThenClosed(
                    _,
                    FoundationProtocolError::TooManyOutstandingCommands
                )
            ));
        } else {
            assert!(
                matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
                "{end:?}"
            );
        }
        assert_eq!(owner.logout_calls.get(), 1);
        if preheld && extra == Extra::StaleFlood {
            assert!(owner.retry_waited.get());
        }
        assert_eq!(
            owner.moves.get(),
            1 + usize::from(preheld) + usize::from(extra != Extra::Second)
        );
        Ok(())
    }

    fn run_case(house: bool, preheld: bool, extra: Extra) -> TestResult {
        run_route(house, false, preheld, extra)
    }

    fn run_route(house: bool, exit: bool, preheld: bool, extra: Extra) -> TestResult {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .start_paused(true)
                    .build()
                    .map_err(|error| error.to_string())?
                    .block_on(scenario(house, exit, preheld, extra))
                    .map_err(|error| error.to_string())
            })?
            .join()
            .map_err(|_| "refused logout scenario panicked")??;
        Ok(())
    }

    #[test]
    fn house_retained_live() -> TestResult {
        run_case(true, false, Extra::Retained)
    }

    #[test]
    fn house_pending_live() -> TestResult {
        run_case(true, false, Extra::Pending)
    }

    #[test]
    fn house_pending_preheld() -> TestResult {
        run_case(true, true, Extra::Pending)
    }

    #[test]
    fn house_stale_live() -> TestResult {
        run_case(true, false, Extra::OldSession)
    }

    #[test]
    fn house_stale_preheld() -> TestResult {
        run_case(true, true, Extra::OldSession)
    }

    #[test]
    fn channel_retained_live() -> TestResult {
        run_case(false, false, Extra::Retained)
    }

    #[test]
    fn channel_pending_live() -> TestResult {
        run_case(false, false, Extra::Pending)
    }

    #[test]
    fn channel_pending_preheld() -> TestResult {
        run_case(false, true, Extra::Pending)
    }

    #[test]
    fn channel_stale_live() -> TestResult {
        run_case(false, false, Extra::OldSession)
    }

    #[test]
    fn channel_stale_preheld() -> TestResult {
        run_case(false, true, Extra::OldSession)
    }

    #[test]
    fn house_distinct_second() -> TestResult {
        run_case(true, true, Extra::Second)
    }

    #[test]
    fn channel_distinct_second() -> TestResult {
        run_case(false, false, Extra::Second)
    }

    #[test]
    fn house_entry_unbound_logout_live() -> TestResult {
        run_route(true, false, false, Extra::Unbound)
    }

    #[test]
    fn house_entry_unbound_logout_preheld() -> TestResult {
        run_route(true, false, true, Extra::Unbound)
    }

    #[test]
    fn house_exit_unbound_logout_live() -> TestResult {
        run_route(true, true, false, Extra::Unbound)
    }

    #[test]
    fn house_exit_unbound_logout_preheld() -> TestResult {
        run_route(true, true, true, Extra::Unbound)
    }

    #[test]
    fn house_live_stale_logout_keeps_capacity() -> TestResult {
        run_route(true, false, false, Extra::StaleFlood)
    }

    #[test]
    fn house_preheld_stale_logout_keeps_capacity() -> TestResult {
        run_route(true, false, true, Extra::StaleFlood)
    }
}
