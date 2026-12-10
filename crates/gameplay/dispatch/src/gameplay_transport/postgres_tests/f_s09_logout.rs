//! S09 logout over the gameplay wire with the composed PostgreSQL owner.
use super::autowalk_fixtures::{at, place, read, send};
use super::fixture::{Harness, debug, id, join_two, run};
use super::{Dependencies, TestResult, prepare_current_session, track};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::fresh_admission::{ExpiredLossReleaseV1, FreshAdmissionStore};
use crate::foundation::{
    AuthenticatedTransportRefV1, ChannelRuntimeV1, ExactActorRef, GameSessionId, GameSessionState,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome,
    FreshAdmissionAttempt, FreshAdmissionAuthority, IDLE_LIVENESS, LivenessPolicy, LogoutReply,
    ResumeAttempt, serve_admitted,
};
use crate::map::boot::{BootPins, boot};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::logout::{
    COMMAND_TYPE_LOGOUT_INTENT, LogoutResult, decode_logout_result,
};
use oteryn_protocol_oteryn::{
    CommandStatus, MessageType, decode_command_result, decode_liveness_probe, decode_state_delta,
    decode_wire_envelope, encode_liveness_ack,
    target_move::{COMMAND_TYPE_TARGET_MOVE_INTENT, TargetMoveIntent, encode_target_move_intent},
    tutorial_notices::{TutorialNotice, decode_tutorial_notice},
    world_spatial::{StepDirection, WorldSpatialObservation},
};
use std::cell::{Cell, RefCell};
use std::time::Duration;
use tokio::io::DuplexStream;
use tokio::time::Instant;

#[derive(Clone, Copy)]
enum ClientFlow {
    SafeZone,
    FightThenSafeZone,
    LostReply,
    Idle,
    Reconnect,
}

#[test]
fn safe_pz_wire_logout_accepts_and_writes_final_position_once() -> TestResult {
    scenario(
        "safe_pz_wire_logout_accepts_and_writes_final_position_once",
        ClientFlow::SafeZone,
    )
}

#[test]
fn wire_logout_refuses_outside_pz_during_fight_then_accepts_inside() -> TestResult {
    scenario(
        "wire_logout_refuses_outside_pz_during_fight_then_accepts_inside",
        ClientFlow::FightThenSafeZone,
    )
}

#[test]
fn lost_wire_logout_reply_leaves_one_save_after_release_retry() -> TestResult {
    scenario(
        "lost_wire_logout_reply_leaves_one_save_after_release_retry",
        ClientFlow::LostReply,
    )
}

fn scenario(name: &'static str, flow: ClientFlow) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || wire_logout(name, flow))
}

async fn logout_result(
    client: &mut DuplexStream,
    command: u64,
) -> TestResult<(CommandStatus, LogoutResult)> {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            assert_eq!(result.command_id, command);
            return Ok((
                result.status,
                decode_logout_result(result.payload).map_err(debug)?,
            ));
        }
    }
}

fn bundle() -> TestResult<(Vec<u8>, crate::map::BundlePins)> {
    use oteryn_world_bundle::sector::{Attrs, Item, Tile};
    use oteryn_world_bundle::writer::{
        self, BuildClass, Extent, Family, Identity, Manifest, PaletteEntry, Sector, Terrain,
        TerrainKind,
    };
    let manifest = Manifest {
        format: writer::FORMAT.into(),
        min_reader_version: writer::VERSION,
        projection_class: "server".into(),
        compiler_version: "engineering".into(),
        build_class: BuildClass::Production,
        identity: Identity {
            project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
            world_schema_version: "world-schema-1".into(),
            content_revision: "rev-1".into(),
            ..Default::default()
        },
        world: Extent {
            min_x: 0,
            min_y: 0,
            max_x: 32,
            max_y: 32,
            floors: vec![-7],
        },
        palette: vec![PaletteEntry {
            key: "oteryn:terrain.tibia.i4526".into(),
            family: Family::Terrain,
            id: 0,
            terrain: Some(Terrain {
                kind: TerrainKind::Ground,
                walkable: Some(true),
                ground_speed: Some(150),
                blocks_projectile: None,
            }),
        }],
        draft_areas: vec![],
        skipped_provisional_keys: vec![],
        dropped_teleports: vec![],
        spawns: Default::default(),
        npcs: Default::default(),
        subareas: Default::default(),
    };
    let bytes = writer::write(
        &manifest,
        &[Sector {
            floor: -7,
            sx: 0,
            sy: 0,
            tiles: (0..2)
                .map(|x| Tile {
                    x,
                    y: 0,
                    flags: if x == 1 { 1 } else { 0 },
                    house: 0,
                    zones: vec![],
                    items: vec![Item {
                        palette: 0,
                        depth: 0,
                        attrs: Attrs::default(),
                    }],
                })
                .collect(),
        }],
        &Default::default(),
    )
    .map_err(debug)?;
    let digest = writer::read(&bytes).map_err(debug)?.digest;
    Ok((
        bytes,
        crate::map::BundlePins {
            digest,
            project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
            world_schema_version: "world-schema-1".into(),
            content_revision: "rev-1".into(),
            production: true,
        },
    ))
}

fn wire_logout(name: &'static str, flow: ClientFlow) -> TestResult {
    run(async |admin| {
        let tag = match flow {
            ClientFlow::SafeZone => "s09_safe",
            ClientFlow::FightThenSafeZone => "s09_fight",
            ClientFlow::LostReply => "s09_lost",
            ClientFlow::Idle => "s09_idle",
            ClientFlow::Reconnect => "s09_resume",
        };
        let h = Harness::create_with_admission_seed(admin, tag, true, false).await?;
        let recovery = if matches!(flow, ClientFlow::Reconnect) {
            let recovery = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            Some(recovery)
        } else {
            prepare_current_session(&h).await?;
            None
        };
        let seal = h.recovery.seal_current().map_err(debug)?;
        let character = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let active = controller.active().ok_or("active")?;
        deps.room = pin.qualified_room().clone();
        let (bytes, pins) = bundle()?;
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let start = TilePos {
            x: 0,
            y: 0,
            floor: -7,
        };
        let world = boot(
            &bytes,
            &BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start,
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |_| None,
        )
        .map_err(debug)?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let content_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            active.identity().server_artifact_digest(),
            active.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            world.map_revision_digest(),
            (i32::from(start.x), 0, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            content_pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(deps.actor, at(i32::from(start.x), 0))
            .map_err(debug)?;
        deps.admitted.runtime_actor = Some(deps.actor);
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &character);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        track(&owner, &deps)?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        // Complete the training admission prerequisites before driving the router directly.
        let store = FreshAdmissionStore::from_root(h.root.clone());
        let current = store.current_session(admitted.game_session_id).await?;
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        owner.admit_loop_training(&mut admitted).await;
        assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
        let capabilities: &[u32] = if matches!(flow, ClientFlow::Idle) {
            &[6, 13, 21, 31, 64]
        } else {
            &[21, 31]
        };
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), capabilities)
                .ok_or("logout and notice capabilities")?;
        let session = admitted.game_session_id;
        sqlx::raw_sql(
            "CREATE TABLE s09_position_writes (x integer, y integer, floor smallint);
             CREATE FUNCTION s09_record_position() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER AS $$
             BEGIN
                 INSERT INTO public.s09_position_writes VALUES (NEW.tile_x, NEW.tile_y, NEW.tile_floor);
                 RETURN NEW;
             END $$;
             CREATE TRIGGER s09_record_position AFTER INSERT OR UPDATE ON game_character_last_positions
             FOR EACH ROW EXECUTE FUNCTION s09_record_position();",
        ).execute(&h.pool).await?;
        if matches!(flow, ClientFlow::Idle | ClientFlow::Reconnect) {
            assert!(h.root.maintain_ready_once().await?);
            idle_case(&h, &owner, admitted, matches!(flow, ClientFlow::Reconnect)).await?;
        } else {
            if matches!(flow, ClientFlow::FightThenSafeZone) {
                let runtime = owner.runtime.lock().await;
                owner.states.attack.lock().await.record_hit_taken(
                    &runtime,
                    deps.actor,
                    session,
                    owner.owner_now(),
                );
            } else {
                place(&owner, admitted, at(1, 0)).await?;
            }
            assert!(h.root.maintain_ready_once().await?);
            let (mut server, mut client) = tokio::io::duplex(1 << 16);
            let serving = async {
                let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
                drop(server);
                end
            };
            let pool = &h.pool;
            let owner_ref = &owner;
            let client_flow = async move {
                loop {
                    if decode_wire_envelope(&read(&mut client).await?)?.message_type()
                        == MessageType::SnapshotCommit
                    {
                        break;
                    }
                }
                let mut command = admitted.continuity.next_command_id;
                send(&mut client, command, COMMAND_TYPE_LOGOUT_INTENT, &[]).await?;
                if matches!(flow, ClientFlow::LostReply) {
                    // Drop both directions after the entire intent entered the transport.
                    drop(client);
                    return Ok(());
                }
                let mut result = logout_result(&mut client, command).await?;
                if matches!(flow, ClientFlow::FightThenSafeZone) {
                    let (status, LogoutResult::InFight { retry_after_ms }) = result else {
                        return Err(format!("expected fight refusal, got {result:?}").into());
                    };
                    assert_eq!(status, CommandStatus::Rejected);
                    assert!((1..=60_000).contains(&retry_after_ms), "{retry_after_ms}");
                    let state: i16 = sqlx::query_scalar(
                    "SELECT session_state FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid",
                ).bind(session.as_bytes().as_slice()).fetch_one(pool).await?;
                    assert_eq!(state, 2, "fight refusal retains the active session");
                    let writes: i64 =
                        sqlx::query_scalar("SELECT count(*) FROM s09_position_writes")
                            .fetch_one(pool)
                            .await?;
                    assert_eq!(writes, 0);
                    place(owner_ref, admitted, at(1, 0)).await?;
                    send(&mut client, command, COMMAND_TYPE_LOGOUT_INTENT, &[]).await?;
                    assert_eq!(
                        logout_result(&mut client, command).await?,
                        (
                            CommandStatus::DuplicateReplay,
                            LogoutResult::InFight { retry_after_ms }
                        ),
                        "replay returns the original refusal even after entering PZ",
                    );
                    command += 1;
                    send(&mut client, command, COMMAND_TYPE_LOGOUT_INTENT, &[]).await?;
                    result = logout_result(&mut client, command).await?;
                }
                assert_eq!(result, (CommandStatus::Accepted, LogoutResult::Accepted));
                Ok::<(), Box<dyn std::error::Error>>(())
            };
            let (end, result) =
                tokio::time::timeout(Duration::from_secs(30), join_two(serving, client_flow))
                    .await?;
            result?;
            assert!(
                matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)),
                "{end:?}"
            );
            assert_eq!(
                store.current_session(session).await?.session_state(),
                GameSessionState::Terminal
            );
            if matches!(flow, ClientFlow::LostReply) {
                let account: String = sqlx::query_scalar(
                "SELECT account_id::text FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid",
            ).bind(session.as_bytes().as_slice()).fetch_one(&h.pool).await?;
                assert!(matches!(
                    store
                        .release_logout_session(
                            session,
                            &account,
                            admitted.controller.ok_or("controller")?.transport
                        )
                        .await?,
                    ExpiredLossReleaseV1::Terminal
                ));
            }
        }
        assert_eq!(
            store.current_session(session).await?.session_state(),
            GameSessionState::Terminal
        );
        let positions: Vec<(i32, i32, i16)> = sqlx::query_as(
            "SELECT tile_x,tile_y,tile_floor FROM game_character_last_positions LIMIT 2",
        )
        .fetch_all(&h.pool)
        .await?;
        let writes: Vec<(i32, i32, i16)> =
            sqlx::query_as("SELECT x,y,floor FROM s09_position_writes LIMIT 2")
                .fetch_all(&h.pool)
                .await?;
        assert_eq!(positions, [(1, 0, 7)]);
        assert_eq!(writes, positions, "only one actual final-position write");
        let training_markers: Vec<String> = sqlx::query_scalar(
            "SELECT cause FROM game_character_training_markers ORDER BY cause LIMIT 3",
        )
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(training_markers, ["logout", "offline_settlement"]);
        drop(owner);
        drop(recovery);
        drop(character);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

#[test]
fn idle_deadline_counts_gameplay_and_defers_while_facts_or_release_are_unavailable() -> TestResult {
    scenario(
        "idle_deadline_counts_gameplay_and_defers_while_facts_or_release_are_unavailable",
        ClientFlow::Idle,
    )
}

#[test]
fn reconnect_after_idle_warning_retains_deadline_and_warns_only_once() -> TestResult {
    scenario(
        "reconnect_after_idle_warning_retains_deadline_and_warns_only_once",
        ClientFlow::Reconnect,
    )
}

struct IdleClock<'owner, 'a, 'f, 's> {
    owner: &'owner ComposedFreshAdmission<'a, 'f, 's>,
    now: Cell<Instant>,
    facts_available: Cell<bool>,
    busy: Cell<bool>,
    releases: RefCell<Vec<LogoutReply>>,
}

impl FreshAdmissionAuthority for IdleClock<'_, '_, '_, '_> {
    async fn admit(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        self.owner.admit(attempt).await
    }

    fn gameplay_idle_now(&self) -> Instant {
        self.now.get()
    }

    fn gameplay_idle_policy(&self) -> crate::gameplay_transport::connection::GameplayIdlePolicy {
        self.owner.gameplay_idle_policy()
    }

    fn observe_gameplay_idle(&self, admitted: AdmittedSession) {
        self.owner.observe_gameplay_idle(admitted);
    }

    fn session_commands(
        &self,
    ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
        self.owner.session_commands()
    }

    async fn enter_input(
        &self,
        session: GameSessionId,
    ) -> Option<crate::gameplay_transport::input_gate::InputPermit<'_>> {
        self.owner.enter_input(session).await
    }

    async fn observe(&self, actor: ExactActorRef) -> Option<WorldSpatialObservation> {
        self.owner.observe(actor).await
    }

    async fn turn_actor(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
    ) -> bool {
        self.owner.turn_actor(actor, session, direction).await
    }

    async fn gameplay_idle_exemptions(
        &self,
        mut admitted: AdmittedSession,
    ) -> Option<(bool, bool)> {
        if !self.facts_available.get() {
            // The same exemption owner sees a pass without a qualified actor.
            admitted.runtime_actor = None;
        }
        self.owner.gameplay_idle_exemptions(admitted).await
    }

    async fn logout_idle(&self, admitted: AdmittedSession) -> LogoutReply {
        let held = self.busy.get().then(|| {
            crate::gameplay_transport::fixture_checkout(
                self.owner.root.checkout_background_semantic_pass(),
            )
        });
        let held = match held.transpose() {
            Ok(held) => held,
            Err(error) => {
                // Record a setup failure that the exact release assertions will reject.
                eprintln!("S09 could not hold the background pass: {error:?}");
                return LogoutReply::Unknown;
            }
        };
        let reply = self.owner.logout_idle(admitted).await;
        drop(held);
        self.releases.borrow_mut().push(reply);
        reply
    }
}

struct IdleClient {
    stream: DuplexStream,
    generation: u64,
    warnings: u32,
}

impl IdleClient {
    async fn until(&mut self, message_type: MessageType) -> TestResult {
        loop {
            let frame = read(&mut self.stream).await?;
            let envelope = decode_wire_envelope(&frame)?;
            match envelope.message_type() {
                MessageType::StateDelta => {
                    let delta = decode_state_delta(envelope.payload())?;
                    if delta.domain_id == 23 {
                        assert_eq!(
                            decode_tutorial_notice(delta.payload).map_err(debug)?,
                            TutorialNotice::StatusText(
                                "There was no variation in your behaviour for 15 minutes. You will be disconnected in one minute if there is no change in your actions until then.".into()
                            )
                        );
                        self.warnings += 1;
                    }
                }
                MessageType::LivenessProbe => {
                    let probe = decode_liveness_probe(envelope.payload())?;
                    let ack = encode_liveness_ack(self.generation, probe, 0)?;
                    crate::gameplay_transport::tcp_tls::write_frame(&mut self.stream, &ack).await?;
                }
                _ => {}
            }
            if envelope.message_type() == message_type {
                return Ok(());
            }
        }
    }

    async fn sample(
        &mut self,
        clock: &IdleClock<'_, '_, '_, '_>,
        now: Instant,
        warnings: u32,
    ) -> TestResult {
        clock.now.set(now);
        self.until(MessageType::LivenessProbe).await?;
        assert_eq!(self.warnings, warnings);
        Ok(())
    }
}

async fn idle_connection(
    admitted: AdmittedSession,
    clock: &IdleClock<'_, '_, '_, '_>,
    client_flow: impl AsyncFnOnce(&mut IdleClient) -> TestResult,
) -> TestResult<ConnectionEnd> {
    let (mut server, stream) = tokio::io::duplex(1 << 16);
    let server_flow = async {
        let end = serve_admitted(
            &mut server,
            admitted,
            clock,
            LivenessPolicy {
                interval: Duration::from_secs(1),
                missed_limit: 10,
            },
        )
        .await;
        drop(server);
        end
    };
    let client_flow = async {
        let mut client = IdleClient {
            stream,
            generation: admitted.continuity.connection_generation,
            warnings: 0,
        };
        client.until(MessageType::SnapshotCommit).await?;
        client_flow(&mut client).await
    };
    let (end, result) =
        tokio::time::timeout(Duration::from_secs(30), join_two(server_flow, client_flow)).await?;
    result?;
    Ok(end)
}

async fn pending_idle_release(h: &Harness) -> TestResult {
    let state: i16 =
        sqlx::query_scalar("SELECT session_state FROM game_durability_reconnect_sessions LIMIT 1")
            .fetch_one(&h.pool)
            .await?;
    let writes: i64 = sqlx::query_scalar("SELECT count(*) FROM s09_position_writes")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(
        (state, writes),
        (2, 0),
        "deferred release retains the active session and does not save"
    );
    Ok(())
}

async fn idle_case(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    reconnect: bool,
) -> TestResult {
    // Tibia Manual, Interface, inactivity logout (docs/reference/tibia-manual/interface.md:235).
    // The fifteenth minute warns and the sixteenth disconnects.
    const WARNING: Duration = Duration::from_secs(15 * 60);
    const REMOVAL: Duration = Duration::from_secs(16 * 60);
    const ONE_MS: Duration = Duration::from_millis(1);

    // Keep the production release's separate monotonic recheck past its deadline.
    // The transport reaches that deadline through the explicitly advanced clock.
    let origin = Instant::now() - Duration::from_secs(2_000);
    let clock = IdleClock {
        owner,
        now: Cell::new(origin),
        facts_available: Cell::new(true),
        busy: Cell::new(false),
        releases: RefCell::new(Vec::new()),
    };
    let mut activity = origin;
    place(owner, admitted, at(1, 0)).await?;
    if reconnect {
        let end = idle_connection(admitted, &clock, async |client| {
            client.sample(&clock, origin + WARNING, 1).await
        })
        .await?;
        let ConnectionEnd::AdmittedThenDisconnected(disconnected) = end else {
            return Err(format!("expected disconnected session after warning, got {end:?}").into());
        };
        assert_eq!(
            owner.lose_control(disconnected, Duration::ZERO, None).await,
            ControlLossResult::Recorded,
        );
        let token = super::house_transfer_fixtures::RecoverySource::token(2)?;
        admitted = owner
            .resume(ResumeAttempt {
                game_session_id: disconnected.game_session_id,
                recovery_material: token.as_bytes(),
                transport: AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?,
                last_applied_server_sequence: disconnected.continuity.server_sequence,
                supported_capabilities: &[21, 31],
            })
            .await
            .map_err(debug)?;
        assert_eq!(admitted.continuity.connection_generation, 2);
        let stale = disconnected.controller.ok_or("old controller")?;
        let account: String = sqlx::query_scalar(
            "SELECT account_id::text FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid",
        )
        .bind(disconnected.game_session_id.as_bytes().as_slice())
        .fetch_one(&h.pool)
        .await?;
        let store = FreshAdmissionStore::from_root(h.root.clone());
        assert!(matches!(
            store
                .release_logout_session(disconnected.game_session_id, &account, stale.transport)
                .await?,
            ExpiredLossReleaseV1::NotApplicable
        ));
        pending_idle_release(h).await?;

        assert_eq!(
            admitted.continuity.gameplay_idle.last_activity(),
            Some(origin)
        );
    }

    let end = idle_connection(admitted, &clock, async |client| {
        if !reconnect {
            client.sample(&clock, origin + WARNING - ONE_MS, 0).await?;
            activity = clock.now.get();
            let command = admitted.continuity.next_command_id;
            let turn = encode_target_move_intent(TargetMoveIntent::Turn(StepDirection::East))
                .map_err(debug)?;
            send(
                &mut client.stream,
                command,
                COMMAND_TYPE_TARGET_MOVE_INTENT,
                &turn,
            )
            .await?;
            let (payload, _) =
                super::autowalk_fixtures::result(&mut client.stream, command).await?;
            assert_eq!(payload, [8, 1], "the in-place turn is accepted");
            // Server relocation exits PZ without refreshing the idle clock.
            place(owner, admitted, at(0, 0)).await?;
            client
                .sample(&clock, activity + WARNING - ONE_MS, 0)
                .await?;
            client.sample(&clock, activity + WARNING, 1).await?;
        }
        let warnings = u32::from(!reconnect);
        client
            .sample(&clock, activity + REMOVAL - ONE_MS, warnings)
            .await?;
        assert!(clock.releases.borrow().is_empty());
        pending_idle_release(h).await?;
        if !reconnect {
            clock.facts_available.set(false);
            client.sample(&clock, activity + REMOVAL, warnings).await?;
            assert!(clock.releases.borrow().is_empty());
            pending_idle_release(h).await?;
            clock.facts_available.set(true);
            {
                let runtime = owner.runtime.lock().await;
                owner.states.attack.lock().await.record_hit_taken(
                    &runtime,
                    admitted.runtime_actor.ok_or("idle actor")?,
                    admitted.game_session_id,
                    owner.owner_now(),
                );
            }
            client.sample(&clock, activity + REMOVAL, warnings).await?;
            assert!(matches!(
                clock.releases.borrow().as_slice(),
                [LogoutReply::Result(LogoutResult::InFight { .. })]
            ));
            pending_idle_release(h).await?;
            place(owner, admitted, at(1, 0)).await?;
            clock.busy.set(true);
            client.sample(&clock, activity + REMOVAL, warnings).await?;
            assert!(matches!(
                clock.releases.borrow().as_slice(),
                [
                    LogoutReply::Result(LogoutResult::InFight { .. }),
                    LogoutReply::Result(LogoutResult::Busy),
                ]
            ));
            pending_idle_release(h).await?;
            clock.busy.set(false);
            h.root.await_ready().await?;
        }
        clock.now.set(activity + REMOVAL);
        use tokio::io::AsyncReadExt;
        let bytes_after_deadline = client.stream.read(&mut [0]).await?;
        assert_eq!(
            bytes_after_deadline, 0,
            "deadline closes without another warning or probe"
        );
        assert_eq!(
            clock.releases.borrow().last(),
            Some(&LogoutReply::Result(LogoutResult::Accepted))
        );
        Ok(())
    })
    .await?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)),
        "{end:?}"
    );
    Ok(())
}
