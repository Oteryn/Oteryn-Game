use super::autowalk_fixtures::{COIN, DOOR, at, bundle, pos, read};
use super::fixture::{Harness, debug, id, join_two, run};
use super::house_transfer_fixtures::{RecoveryIdentifiers, RecoverySource, prepare_owned_session};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, NodeId};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, fresh_capability_selection,
    serve_admitted,
};
use crate::map::boot::{BootPins, BundleWorld, boot};
use crate::map::facts::ItemDefinition;
use oteryn_protocol_oteryn::presentation::{
    CAPABILITY_AMBIENT_SOUND_V1, CAPABILITY_ITEM_EFFECTS_V1, PresentationEvent,
    PresentationEventKind, STATE_DOMAIN_AMBIENT_SOUND, STATE_DOMAIN_ITEM_EFFECTS,
    decode_presentation_batch,
};
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
    encode_step_intent,
};
use oteryn_protocol_oteryn::{
    CommandStatus, MessageType, decode_command_result, decode_snapshot_chunk, decode_state_delta,
    decode_wire_envelope,
};
use oteryn_world_bundle::subarea::{Area, Mask, Run, Table};
use tokio::io::{AsyncWriteExt, DuplexStream};

#[test]
fn f_w24_wire_walk_starts_city_loop_and_clears_at_exit() -> TestResult {
    run_case(
        "f_w24_wire_walk_starts_city_loop_and_clears_at_exit",
        Case::Walk { ambient: true },
    )
}

#[test]
fn f_w24_wire_walk_without_ambient_capability_suppresses_loop_and_revisions() -> TestResult {
    run_case(
        "f_w24_wire_walk_without_ambient_capability_suppresses_loop_and_revisions",
        Case::Walk { ambient: false },
    )
}

#[test]
fn f_w24_wire_reconnect_replaces_an_unapplied_clear_once() -> TestResult {
    run_case(
        "f_w24_wire_reconnect_replaces_an_unapplied_clear_once",
        Case::Reconnect,
    )
}

enum Case {
    Walk { ambient: bool },
    Reconnect,
}

fn run_case(name: &str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    #[cfg(feature = "qualification-clock")]
    if !matches!(case, Case::Walk { ambient: false }) && std::env::var_os(CLOCK_PROBE).is_none() {
        return isolated_clock_case(name);
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || serve_case(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "W24 wire walk panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

// The qualification clock's offset is process-wide and monotonic. Isolate it
// so this test cannot change the clock seen by any other test.
#[cfg(feature = "qualification-clock")]
const CLOCK_PROBE: &str = "OTERYN_W24_TEST_CLOCK";
#[cfg(feature = "qualification-clock")]
const CLOCK_FILE: &str = "OTERYN_QUALIFICATION_CLOCK_FILE";

#[cfg(feature = "qualification-clock")]
fn isolated_clock_case(name: &str) -> TestResult {
    let (_, module) = module_path!().split_once("::").ok_or("module name")?;
    let path = std::env::temp_dir().join(format!("oteryn-w24-clock-{}-{name}", std::process::id()));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    let status = std::process::Command::new(std::env::current_exe()?)
        .args(["--exact", &format!("{module}::{name}"), "--nocapture"])
        .env(CLOCK_PROBE, &path)
        .env(CLOCK_FILE, &path)
        .status();
    std::fs::remove_file(path)?;
    assert!(status?.success());
    Ok(())
}

#[cfg(feature = "qualification-clock")]
fn advance_clock_to(path: &std::path::Path, minute: u64) -> TestResult {
    use crate::world_clock::{TIBIAN_MINUTE_MS, now_utc_ms, qualification_offset_ms};
    let cycle_ms = 1_440 * TIBIAN_MINUTE_MS;
    let now = now_utc_ms().ok_or("missing wall clock")?;
    let ahead = (minute * TIBIAN_MINUTE_MS + cycle_ms - now % cycle_ms) % cycle_ms;
    std::fs::write(path, (qualification_offset_ms() + ahead).to_string())?;
    Ok(())
}

fn city_world(
    deps: &Dependencies,
    generation: &crate::content::ActiveGeneration,
) -> TestResult<BundleWorld> {
    let index = generation
        .native_gameplay()
        .and_then(|native| native.item_index())
        .ok_or("item index")?;
    let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
    let (bytes, mut pins) = bundle(
        reference(DOOR).ok_or("door reference")?.get() - 1,
        reference(COIN).ok_or("coin reference")?.get() - 1,
    )?;
    let mut fixture = oteryn_world_bundle::bundle::read(&bytes)?;
    // Keep the existing walkable room and place two city cells around an uncovered exit.
    let hash = "a".repeat(64);
    let area = |id, key: &str, name: &str, parent| Area {
        id,
        key: format!("oteryn:content.area.{key}"),
        name: name.into(),
        parent,
        source_record_sha256: hash.clone(),
        town_id: None,
        hometown: false,
        temple: None,
    };
    let mask = |subarea| Mask {
        subarea,
        asset: format!("content/assets/files/subarea-{subarea:04}-{hash}.bmp.lzma"),
        compressed_sha256: hash.clone(),
        bmp_sha256: hash.clone(),
        source_record_sha256: hash.clone(),
        source_tiles: 1,
        admitted_tiles: 1,
    };
    fixture.manifest.subareas = Table {
        client_version: "15.30".into(),
        candidate_sha256: hash.clone(),
        areas: vec![
            area(1, "region.thais", "Thais region", None),
            area(2, "city.thais", "Thais", Some(1)),
            area(3, "region.edron", "Edron region", None),
            area(4, "city.edron", "Edron", Some(3)),
        ],
        masks: vec![mask(2), mask(4)],
        runs: vec![
            Run {
                floor: -7,
                y: 2,
                begin: 1,
                end: 2,
                subarea: 2,
            },
            Run {
                floor: -7,
                y: 3,
                begin: 2,
                end: 3,
                subarea: 4,
            },
        ],
        ..Table::default()
    };
    let bytes =
        oteryn_world_bundle::writer::write(&fixture.manifest, &fixture.sectors, &fixture.spawns)?;
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    boot(
        &bytes,
        &BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: pos(1, 1),
        },
        deps.admitted.world_id,
        deps.admitted.channel_id,
        |key| {
            Some(ItemDefinition {
                reference: reference(key)?,
                solid: Some(key == DOOR),
                blocks_projectile: key == DOOR,
                pickupable: key == COIN,
                door: key == DOOR,
            })
        },
    )
    .map_err(debug)
}

fn serve_case(case: Case) -> TestResult {
    run(async |admin| {
        reset();
        let harness = Harness::create_with_admission_seed(admin, "f_w24_wire", true, false).await?;
        let recovery = if matches!(case, Case::Reconnect) {
            let source = RecoverySource::start(&harness).await?;
            prepare_owned_session(&harness).await?;
            Some(source)
        } else {
            prepare_current_session(&harness).await?;
            None
        };
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, activation_pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        deps.room = activation_pin.qualified_room().clone();
        let generation = controller.active().ok_or("active generation")?;
        let world = city_world(&deps, generation)?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let frame = world.frame_binding_digest(deps.admitted.world_id);
        // Movement equipment reads require the activation record for the pinned bundle.
        let world_id = deps.admitted.world_id.as_bytes().as_slice();
        let channel_id = deps.admitted.channel_id.as_bytes().as_slice();
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(world_id)
            .bind(channel_id)
            .execute(&harness.pool)
            .await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
            .bind(world_id)
            .bind(channel_id)
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(frame.as_slice())
            .execute(&harness.pool)
            .await?;
        deps.combat_room = Some(
            deps.room
                .bundle_view(
                    cells.clone(),
                    frame,
                    world.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: 1,
                        y: 1,
                        floor: 7,
                    },
                )
                .ok_or("bundle presentation room")?,
        );
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            frame,
            world.map_revision_digest(),
            (1, 1, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            4,
            pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let (current, _) = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                deps.admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&harness, &authority);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.item_fence =
            Some(crate::gameplay_transport::item_fence_of(current).ok_or("current item fence")?);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        // Keep the shared sound refresh active even without ambient negotiation.
        let mut caps = vec![6];
        if !matches!(case, Case::Walk { ambient: false }) {
            caps.push(CAPABILITY_AMBIENT_SOUND_V1);
        }
        caps.push(CAPABILITY_ITEM_EFFECTS_V1);
        admitted.continuity.selected_capabilities = fresh_capability_selection(&owner, &caps)
            .await
            .ok_or("wire selection")?;
        assert_eq!(admitted.continuity.selected_capabilities.as_slice(), &caps);
        let Case::Walk { ambient } = case else {
            owner.evidence = &recovery.as_ref().ok_or("recovery source")?.evidence;
            return reconnect_after_lost_clear(&owner, admitted).await;
        };
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let client_flow = async {
            let outcome = walk_wire(&mut client, ambient).await;
            client.shutdown().await?;
            outcome
        };
        let (end, outcome) = join_two(
            crate::durability::DurabilityRoot::with_holder_owner(serve_admitted(
                &mut server,
                admitted,
                &owner,
                IDLE_LIVENESS,
            )),
            client_flow,
        )
        .await;
        outcome?;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        let final_at = owner
            .runtime
            .lock()
            .await
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position();
        assert_eq!(final_at, at(1, 3));
        Ok(())
    })
}

fn current_city_cue(day: u32, night: u32) -> TestResult<u32> {
    use crate::world_clock::{DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS, WorldClockSource, now_utc_ms};
    let minute = WorldClockSource::new(DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS)
        .tibian_minute(now_utc_ms().ok_or("missing wall clock")?)
        .ok_or("missing Tibian time")?;
    // Crystal 201189f8 ambient_sounds.lua:8-12,43-50 and creatures_definitions.hpp:862-901.
    Ok(if (360..1050).contains(&minute) {
        day
    } else {
        night
    })
}

async fn walk_wire(client: &mut DuplexStream, ambient: bool) -> TestResult {
    let mut received = AmbientFrames::default();
    received.wait_for_snapshot(client).await?;
    assert_eq!(received.snapshot_revision, ambient.then_some(0));
    if ambient {
        received.wait_for_cues(client, 1).await?;
        assert_eq!(received.cues, [0], "outside the city");
    }
    #[cfg(feature = "qualification-clock")]
    let clock_file = std::env::var_os(CLOCK_PROBE).map(std::path::PathBuf::from);
    #[cfg(feature = "qualification-clock")]
    if let Some(path) = &clock_file {
        advance_clock_to(path, 600)?;
    }
    let before = current_city_cue(25, 28)?;
    step(client, &mut received, 1, CommandStatus::Accepted).await?;
    if ambient {
        received.wait_for_cues(client, 2).await?;
        let after = current_city_cue(25, 28)?;
        assert!(
            [before, after].contains(&received.cues[1]),
            "{:?}",
            received.cues
        );
    }
    #[cfg(feature = "qualification-clock")]
    if let Some(path) = &clock_file {
        assert_eq!(received.cues, [0, 25]);
        advance_clock_to(path, 1050)?;
        received.wait_for_cues(client, 3).await?;
        assert_eq!(received.cues, [0, 25, 28]);
    }
    let before_exit = received.cues.len();
    // Resend the same numbered step, then issue a new step. Only the latter can leave the city.
    step(client, &mut received, 1, CommandStatus::DuplicateReplay).await?;
    step(client, &mut received, 2, CommandStatus::Accepted).await?;
    step(client, &mut received, 2, CommandStatus::DuplicateReplay).await?;
    if ambient {
        received.wait_for_cues(client, before_exit + 1).await?;
        assert_eq!(received.cues.len(), before_exit + 1);
        assert_eq!(received.cues.last(), Some(&0));
    } else {
        assert_eq!(received.cues, [0_u32; 0], "unselected ambient domain");
    }
    Ok(())
}

async fn step(
    client: &mut DuplexStream,
    received: &mut AmbientFrames,
    id: u64,
    status: CommandStatus,
) -> TestResult {
    received
        .step(client, id, StepDirection::South, status)
        .await
}

#[derive(Default)]
struct AmbientFrames {
    snapshot_finished: bool,
    generation: u64,
    sequence: u64,
    payloads: Vec<Vec<u8>>,
    snapshot_revision: Option<u64>,
    cues: Vec<u32>,
    reply: Option<(u64, CommandStatus, StepDisposition)>,
}

impl AmbientFrames {
    async fn wait_for_snapshot(&mut self, client: &mut DuplexStream) -> TestResult {
        while !self.snapshot_finished {
            self.read(client).await?;
        }
        Ok(())
    }

    async fn step(
        &mut self,
        client: &mut DuplexStream,
        id: u64,
        direction: StepDirection,
        status: CommandStatus,
    ) -> TestResult {
        let frame = oteryn_protocol_oteryn::encode_client_command(
            self.generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: id,
                command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                payload: &encode_step_intent(direction),
            },
        )?;
        crate::gameplay_transport::tcp_tls::write_frame(client, &frame).await?;
        while self.read(client).await?.is_none() {}
        assert_eq!(
            self.reply.take(),
            Some((id, status, StepDisposition::Moved))
        );
        Ok(())
    }

    async fn wait_for_cues(&mut self, client: &mut DuplexStream, count: usize) -> TestResult {
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while self.cues.len() < count {
                self.read(client).await?;
            }
            Ok(())
        })
        .await
        .map_err(|_| format!("expected {count} ambient cues, received {:?}", self.cues))?
    }

    async fn read(&mut self, client: &mut DuplexStream) -> TestResult<Option<()>> {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        self.sequence = self.sequence.max(envelope.server_sequence());
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                let (_, domains) = decode_snapshot_chunk(envelope.payload())?;
                for domain in domains {
                    if domain.domain_id == STATE_DOMAIN_AMBIENT_SOUND {
                        assert!(domain.payload.is_empty());
                        self.snapshot_revision = Some(domain.revision);
                    }
                }
            }
            MessageType::SnapshotCommit => {
                self.snapshot_finished = true;
                self.generation = envelope.connection_generation();
            }
            MessageType::StateDelta => {
                let delta = decode_state_delta(envelope.payload())?;
                match delta.domain_id {
                    STATE_DOMAIN_AMBIENT_SOUND => {
                        assert_eq!(envelope.connection_generation(), self.generation);
                        let events = decode_presentation_batch(delta.payload).map_err(debug)?;
                        let [
                            PresentationEvent {
                                kind: PresentationEventKind::AmbientSound { cue_id },
                                ..
                            },
                        ] = events.as_slice()
                        else {
                            return Err(format!("unexpected ambient batch {events:?}").into());
                        };
                        assert_eq!(delta.base_revision, u64::try_from(self.cues.len())?);
                        assert_eq!(delta.new_revision, delta.base_revision + 1);
                        self.cues.push(*cue_id);
                        self.payloads.push(delta.payload.to_vec());
                    }
                    STATE_DOMAIN_ITEM_EFFECTS => {
                        return Err("STEP unexpectedly emitted an item-effect delta".into());
                    }
                    _ => {}
                }
            }
            MessageType::CommandResult => {
                let reply = decode_command_result(envelope.payload())?;
                self.reply = Some((
                    reply.command_id,
                    reply.status,
                    decode_step_result(reply.payload).map_err(debug)?,
                ));
                return Ok(Some(()));
            }
            _ => {}
        }
        Ok(None)
    }
}

async fn reconnect_after_lost_clear(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use crate::durability::DurabilityRoot;
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::gameplay_transport::connection::{ControlLossResult, admit_frame};
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::recovery::{
        ClientResumeValue, decode_server_resume_accepted, encode_client_resume,
    };
    use std::time::Duration;

    #[cfg(feature = "qualification-clock")]
    if let Some(path) = std::env::var_os(CLOCK_PROBE) {
        advance_clock_to(std::path::Path::new(&path), 600)?;
    }
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let original = async {
        let mut received = AmbientFrames::default();
        received.wait_for_snapshot(&mut client).await?;
        assert_eq!(received.snapshot_revision, Some(0));
        received.wait_for_cues(&mut client, 1).await?;
        assert_eq!(received.cues, [0]);
        let before = current_city_cue(25, 28)?;
        step(&mut client, &mut received, 1, CommandStatus::Accepted).await?;
        received.wait_for_cues(&mut client, 2).await?;
        assert!([before, current_city_cue(25, 28)?].contains(&received.cues[1]));
        step(&mut client, &mut received, 2, CommandStatus::Accepted).await?;
        assert_eq!(
            received.cues.len(),
            2,
            "the client has applied the exit reply only"
        );
        let applied = received.sequence;
        let before = current_city_cue(3, 36)?;
        received
            .step(&mut client, 3, StepDirection::East, CommandStatus::Accepted)
            .await?;
        received.wait_for_cues(&mut client, 4).await?;
        assert_eq!(received.cues[2], 0);
        assert!([before, current_city_cue(3, 36)?].contains(&received.cues[3]));
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>((received, applied))
    };
    let (end, original) = join_two(
        DurabilityRoot::with_holder_owner(serve_admitted(
            &mut server,
            admitted,
            owner,
            IDLE_LIVENESS,
        )),
        original,
    )
    .await;
    let (original, applied) = original?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("original connection ended with {end:?}").into());
    };
    // The probe read the clear and Edron delta to verify that the old transport
    // sent them. The reconnecting client only applied frames through the exit reply.
    assert!(applied < original.sequence && original.sequence <= lost.continuity.server_sequence);
    drop(client);
    record_ambient_capture(&original)?;

    super::maintain_ready(owner.root).await?;
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let token = RecoverySource::token(7)?;
    let resume = encode_client_resume(&ClientResumeValue {
        game_session_id: lost.game_session_id,
        reconnect_material: token.as_bytes(),
        last_applied_server_sequence: applied,
        schema_revision: 1,
        client_build_id: "w24-reconnect",
        supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
    })?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let frame = read_frame(&mut server).await?;
        let resumed = admit_frame(&mut server, &frame, owner, &RecoveryIdentifiers(10))
            .await
            .map_err(|error| format!("replacement admission: {error:?}"))?;
        assert_eq!(resumed.game_session_id, lost.game_session_id);
        assert_eq!(resumed.runtime_actor, lost.runtime_actor);
        assert_eq!(resumed.continuity.next_command_id, 4);
        assert_eq!(
            resumed.continuity.connection_generation,
            lost.continuity.connection_generation + 1
        );
        Ok::<_, Box<dyn std::error::Error>>(
            serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS).await,
        )
    };
    let driving = async {
        let result = async {
            let before = current_city_cue(3, 36)?;
            write_frame(&mut client, &resume).await?;
            let frame = read(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            assert_eq!(envelope.message_type(), MessageType::ServerResumeAccepted);
            let accepted = decode_server_resume_accepted(envelope.payload())?;
            assert_eq!(accepted.connection_generation, 2);
            assert_eq!(
                accepted.selected_capabilities,
                lost.continuity.selected_capabilities.as_slice()
            );

            let mut received = AmbientFrames::default();
            received.wait_for_snapshot(&mut client).await?;
            assert_eq!(received.snapshot_revision, Some(0));
            assert_eq!(received.generation, 2);
            received.wait_for_cues(&mut client, 1).await?;
            let edron = received.cues[0];
            assert!([before, current_city_cue(3, 36)?].contains(&edron));
            assert_ne!(
                edron, original.cues[1],
                "resume must replace the Thais loop"
            );
            step(&mut client, &mut received, 4, CommandStatus::Accepted).await?;
            received
                .step(
                    &mut client,
                    4,
                    StepDirection::South,
                    CommandStatus::DuplicateReplay,
                )
                .await?;
            received.wait_for_cues(&mut client, 2).await?;
            assert_eq!(received.cues, [edron, 0]);
            Ok::<_, Box<dyn std::error::Error>>(())
        }
        .await;
        client.shutdown().await?;
        result
    };
    let (end, driving) = join_two(DurabilityRoot::with_holder_owner(serving), driving).await;
    driving?;
    assert!(matches!(end?, ConnectionEnd::AdmittedThenDisconnected(_)));
    let (current, _) = FreshAdmissionStore::from_root(owner.root.clone())
        .current_session_at(lost.game_session_id)
        .await?;
    assert_eq!(current.current_connection_generation().get(), 2);
    let actor = lost.runtime_actor.ok_or("missing actor")?;
    let position = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    assert_eq!(position, at(2, 4));
    Ok(())
}

fn record_ambient_capture(received: &AmbientFrames) -> TestResult {
    let Some(directory) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return Ok(());
    };
    let directory = std::path::PathBuf::from(directory);
    std::fs::write(directory.join("w24-city.bin"), &received.payloads[1])?;
    std::fs::write(directory.join("w24-outside.bin"), &received.payloads[2])?;
    std::fs::write(
        directory.join("w24-expected.txt"),
        format!("outside=0\ncity={}\n", received.cues[1]),
    )?;
    Ok(())
}
