//! M06: earn the authored gate predicates over production owners and exercise them over USE.
use super::fixture::{Harness, debug, id};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, SessionContinuity, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1;
use crate::foundation::{GameSessionId, GameSessionState, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ConnectionEnd, ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};
use crate::map::{door::DoorEntryRequirement, overlay::TilePos, view::placement_key};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
use oteryn_protocol_oteryn::logout::{
    CAPABILITY_LOGOUT_V1, COMMAND_TYPE_LOGOUT_INTENT, LogoutResult, decode_logout_result,
};
use oteryn_protocol_oteryn::npc_service::{CAPABILITY_NPC_SERVICE_V1, NpcIntentDisposition};
use oteryn_protocol_oteryn::world_map::{
    CAPABILITY_WORLD_MAP_VIEW_V1, MapOrigin, STATE_DOMAIN_WORLD_MAP_VIEW,
};
use oteryn_protocol_oteryn::world_object::{
    CAPABILITY_ITEM_USE_V1, CAPABILITY_WORLD_INTERACTION_V1, COMMAND_TYPE_USE_INTENT,
    UseDisposition, WorldObjectTarget, decode_use_result, encode_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use oteryn_protocol_oteryn::world_spatial::{CAPABILITY_PACED_MOVEMENT_V1, StepDirection};
use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;
use oteryn_protocol_oteryn::{ClientCommandValue, CommandStatus, MessageType};
use oteryn_session::{Admission, Session, SessionError, read_frame, write_frame};
use std::sync::Arc;
use std::time::Duration;

const OUTFOX: &str = "oteryn:quest-progress/quest/u8_1/to_outfox_afox_quest";
const CAPABILITIES: &[u32] = &[
    CAPABILITY_NPC_SERVICE_V1,
    oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    CAPABILITY_WORLD_SPATIAL_ENTITIES,
    CAPABILITY_WORLD_INTERACTION_V1,
    CAPABILITY_PACED_MOVEMENT_V1,
    CAPABILITY_ITEM_USE_V1,
    CAPABILITY_WORLD_MAP_VIEW_V1,
    CAPABILITY_LOGOUT_V1,
];

#[derive(Clone, Copy)]
struct Door {
    tile: TilePos,
    start: TilePos,
    step_back: StepDirection,
    appearances: [u16; 2],
}

#[test]
fn m06_desert_level_door_opens_after_earned_level_and_relog() -> TestResult {
    run(
        "m06_desert_level_door",
        Door {
            tile: TilePos {
                x: 32673,
                y: 32100,
                floor: -8,
            },
            start: TilePos {
                x: 32673,
                y: 32101,
                floor: -8,
            },
            step_back: StepDirection::South,
            // Authored Desert placement and the server level-door pair.
            appearances: [5102, 5103],
        },
        DoorEntryRequirement::Level(20),
    )
}

#[test]
fn m06_mining_helmet_door_opens_after_budrik_acceptance_and_relog() -> TestResult {
    run(
        "m06_mining_helmet_door",
        Door {
            tile: TilePos {
                x: 32467,
                y: 31969,
                floor: -5,
            },
            start: TilePos {
                x: 32467,
                y: 31968,
                floor: -5,
            },
            step_back: StepDirection::North,
            // Authored Mining Helmet placement and the server quest-door pair.
            appearances: [6260, 6261],
        },
        DoorEntryRequirement::Storage(41492),
    )
}

fn run(name: &'static str, door: Door, expected: DoorEntryRequirement) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, name, false, false).await?;
        eprintln!("POSTGRES_CASE_STARTED {name}");
        let result = journey(&h, door, expected).await;
        h.cleanup().await?;
        result?;
        eprintln!("POSTGRES_CASE_COMPLETED {name} client_replays=4");
        Ok(())
    })
}

async fn journey(h: &Harness, door: Door, expected: DoorEntryRequirement) -> TestResult {
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native content")?;
    let world = super::source_world_crop::compiled_region(
        TilePos {
            x: door.tile.x - 1,
            y: door.tile.y - 2,
            ..door.tile
        },
        TilePos {
            x: door.tile.x + 1,
            y: door.tile.y + 2,
            ..door.tile
        },
        door.start,
        native,
    )?;
    let key = placement_key(door.tile, 1).ok_or("authored door placement")?;
    let requirement = world
        .facts()
        .doors()
        .opening_requirement(key)
        .ok_or("authored door requirement")?;
    assert_eq!(requirement, expected);
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(world_id);
    let map = world.map_revision_digest();
    let start = local(door.start);
    let room = activation
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            map,
            crate::content::NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("authored door bundle room")?;
    let identity = generation.identity();
    let pin = crate::foundation::ChannelContentPin::from_activation(
        world_id,
        1,
        identity.server_artifact_digest(),
        identity.client_artifact_digest(),
        frame,
        map,
        (start.x, start.y, start.floor),
    );
    let deps =
        Dependencies::with_content_and_capacity(pin, room.clone(), native.spell_book().clone(), 8)?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(world_id.as_bytes().as_slice()).bind(deps.admitted.channel_id.as_bytes().as_slice())
        .execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(world_id.as_bytes().as_slice()).bind(deps.admitted.channel_id.as_bytes().as_slice())
        .bind(identity.server_artifact_digest().as_slice()).bind(identity.client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;

    let request = super::prepare_current_session(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&room), Some(&room));
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(
        load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    ));
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    let mut account = deps.admitted;
    if matches!(requirement, DoorEntryRequirement::Level(_)) {
        // A returning trained character has progression before its vocation can be installed.
        owner.admit_progression_session(&mut account).await;
        super::house_resident_reads_fixtures::prepare_logout_vocation(&owner, account).await?;
    }
    let mut player = admit(
        h,
        &owner,
        account,
        deps.admitted.game_session_id,
        deps.actor,
        &request,
    )
    .await?;
    let character = player.item_fence.ok_or("admitted item fence")?.character_id;
    if let DoorEntryRequirement::Level(level) = requirement {
        seed_just_below(&owner, &player, level).await?;
        assert_eq!(progression(&owner, character).await?.0, level - 1);
    } else {
        assert_eq!(quest_track(&owner, character).await?, None);
    }

    let mut target = WorldObjectTarget {
        placement: [
            world.base().digest().as_slice(),
            key.to_be_bytes().as_slice(),
        ]
        .concat(),
        expected_revision: 0,
    };
    assert_eq!(position(&owner, &player).await?, start);
    assert_eq!(
        use_door(&mut owner, &mut player, &target).await?,
        (CommandStatus::Accepted, UseDisposition::Locked)
    );
    assert_eq!(position(&owner, &player).await?, start);
    assert_eq!(world.facts().doors().revision(key), 0);

    if let DoorEntryRequirement::Level(level) = requirement {
        earn_level(&owner, &player, level).await?;
    } else {
        let [budrik] = super::classic_quests_fixtures::install_with_offsets(
            &owner,
            &player,
            ["oteryn:npc.budrik"],
            Some([(-1, 0)]),
        )
        .await?;
        // NPC focus belongs to the live connection, so keep the whole exchange on it.
        let words = ["hi", "mission", "yes"];
        let replies = tokio::time::timeout(
            Duration::from_secs(30),
            super::l6_paradox_story_fixtures::conversation(&mut owner, &mut player, budrik, &words),
        )
        .await??;
        assert_eq!(replies.len(), words.len());
        for (word, reply) in words.into_iter().zip(replies) {
            assert_eq!(
                reply.disposition,
                NpcIntentDisposition::Ok,
                "Budrik: {word}"
            );
        }
        assert_eq!(quest_track(&owner, character).await?, Some(1));
    }

    replay_opening(&mut owner, &mut player, door, &target).await?;
    assert_eq!(position(&owner, &player).await?, local(door.tile));
    assert_eq!(world.facts().doors().revision(key), 1);
    super::desert_earned_route_fixtures::step(&mut owner, &mut player, door.step_back).await?;
    assert_eq!(position(&owner, &player).await?, start);
    assert!(world.facts().doors().blocks(door.tile));
    target.expected_revision = world.facts().doors().revision(key);
    assert_eq!(target.expected_revision, 2);

    let xp_before_logout = progression(&owner, character).await?;
    let previous = player.game_session_id;
    let (status, reply) = command(&mut owner, &mut player, COMMAND_TYPE_LOGOUT_INTENT, &[]).await?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        decode_logout_result(&reply).map_err(debug)?,
        LogoutResult::Accepted
    );
    let store = FreshAdmissionStore::from_root(h.root.clone());
    assert_eq!(
        store.current_session_at(previous).await?.0.session_state(),
        GameSessionState::Terminal
    );

    let (session, request) = super::full_world_support::relogin_request(h).await?;
    assert_ne!(session, previous);
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        runtime.commit_fresh_session(reserved).map_err(debug)?
    };
    player = admit(h, &owner, player, session, actor, &request).await?;
    assert_eq!(
        player.item_fence.ok_or("fresh item fence")?.character_id,
        character
    );
    assert_eq!(progression(&owner, character).await?, xp_before_logout);
    if matches!(requirement, DoorEntryRequirement::Storage(_)) {
        assert_eq!(quest_track(&owner, character).await?, Some(1));
    }
    assert_eq!(position(&owner, &player).await?, start);
    replay_opening(&mut owner, &mut player, door, &target).await?;
    assert_eq!(position(&owner, &player).await?, local(door.tile));
    assert_eq!(
        world.facts().doors().revision(key),
        target.expected_revision + 1
    );
    Ok(())
}

async fn admit(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    previous: AdmittedSession,
    session: GameSessionId,
    actor: crate::foundation::ExactActorRef,
    request: &FreshAdmissionCommitRequestV1,
) -> TestResult<AdmittedSession> {
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let transport = current.current_transport().ok_or("current transport")?;
    let (outcome, item_fence, restored) =
        Box::pin(owner.initialize_first_entry(request, session, transport, actor)).await;
    assert_eq!(outcome, FirstEntryOutcome::Positioned);
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("current gameplay fence")?;
    assert!(owner.track_restored(
        session,
        actor,
        &restored.ok_or("admission position")?,
        fence
    ));
    let selected = SelectedCapabilities::select(owner.offered_capabilities(), CAPABILITIES)
        .ok_or("door capabilities")?;
    assert_eq!(selected.as_slice(), CAPABILITIES);
    let admitted = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        controller: Some(ControllerBinding {
            transport,
            account_id: id(40),
        }),
        first_entry: outcome,
        item_fence,
        continuity: SessionContinuity {
            selected_capabilities: selected,
            ..SessionContinuity::FRESH
        },
        ..previous
    };
    owner.admit_quest_session(&admitted).await;
    Ok(admitted)
}

async fn seed_just_below(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: &AdmittedSession,
    level: u32,
) -> TestResult {
    use crate::durability::character_progression::{
        ExperienceAwardRequest, ExperienceCommitOutcome, ExperienceRewardOccurrence,
    };
    let binding = owner
        .progression_binding(player.game_session_id)
        .ok_or("progression binding")?;
    let threshold = binding
        .policy
        .thresholds
        .iter()
        .find(|row| row.level == level)
        .ok_or("door level XP threshold")?;
    let fence = owner
        .current_quest_fence(player.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("level fence")?;
    let (_, xp) = progression(owner, fence.character_id).await?;
    let outcome = owner
        .revision_sequencer
        .acquire(fence.character_id)
        .await
        .commit_experience(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(105)).map_err(debug)?,
                amount: oteryn_simulation_determinism::ExactI64::new(
                    threshold.minimum_experience.get() - xp - 1,
                ),
                context: binding.context.clone(),
                policy_revision: binding.policy_revision.clone(),
                reward_revision: binding.reward_revision.clone(),
                policy: binding.policy.clone(),
            },
            None,
        )
        .await
        .map_err(debug)?;
    assert!(matches!(outcome, ExperienceCommitOutcome::Committed(_)));
    owner
        .states
        .level_refresh
        .mark(crate::gameplay_transport::level_up_live::leveled_character(
            &outcome,
        ));
    Box::pin(
        owner.refresh_level_up_vitals(player.runtime_actor.ok_or("actor")?, player.game_session_id),
    )
    .await;
    Ok(())
}

async fn earn_level(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: &AdmittedSession,
    required: u32,
) -> TestResult {
    let character = player.item_fence.ok_or("level item fence")?.character_id;
    let (_, before) = progression(owner, character).await?;
    // The permitted kill fixture sends a native rat death through the real XP settlement.
    super::qengine_kill_stories_fixtures::death(owner, player, "oteryn:creature.rat", 9000).await?;
    let (level, after) = progression(owner, character).await?;
    assert_eq!(level, required);
    assert!(after > before, "kill reward must cross the XP threshold");
    Box::pin(
        owner.refresh_level_up_vitals(player.runtime_actor.ok_or("actor")?, player.game_session_id),
    )
    .await;
    Ok(())
}

async fn progression(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    character: crate::domain::CharacterId,
) -> TestResult<(u32, i64)> {
    let state = owner
        .root
        .read_character_progression(owner.character, character)
        .await
        .map_err(debug)?
        .ok_or("durable character progression")?;
    Ok((state.level, state.total_experience.get()))
}

async fn quest_track(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    character: crate::domain::CharacterId,
) -> TestResult<Option<i64>> {
    let state = owner
        .root
        .read_character_quest_state(owner.character, character)
        .await
        .map_err(debug)?;
    Ok(state.tracks().get(OUTFOX).copied())
}

fn local(tile: TilePos) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(tile.x),
        y: i32::from(tile.y),
        floor: -i16::from(tile.floor),
    }
}

async fn position(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: &AdmittedSession,
) -> TestResult<MovementLocalPosition> {
    Ok(owner
        .runtime
        .lock()
        .await
        .read_actor_position(player.runtime_actor.ok_or("actor")?)
        .map_err(debug)?
        .position())
}

async fn use_door(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    target: &WorldObjectTarget,
) -> TestResult<(CommandStatus, UseDisposition)> {
    let payload = encode_use_intent(target).map_err(debug)?;
    let (status, reply) = command(owner, player, COMMAND_TYPE_USE_INTENT, &payload).await?;
    Ok((status, decode_use_result(&reply).map_err(debug)?))
}

async fn command(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    kind: u32,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use tokio::io::AsyncWriteExt;
    // Advance the harness's owner clock through input cooldowns, as its STEP helper does.
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("owner clock")?;
    let command_id = player.continuity.next_command_id;
    let generation = player.continuity.connection_generation;
    let frame = oteryn_protocol_oteryn::encode_client_command(
        generation,
        &ClientCommandValue {
            command_id,
            command_type: kind,
            payload,
        },
    )?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let receive = async {
        write_frame(&mut client, &frame).await?;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = crate::foundation::decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::CommandResult {
                let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
                assert_eq!(envelope.connection_generation(), generation);
                assert_eq!(result.command_id, command_id);
                client.shutdown().await?;
                return Ok::<_, Box<dyn std::error::Error>>((
                    result.status,
                    result.payload.to_vec(),
                ));
            }
        }
    };
    let (end, reply) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(
            async {
                let end = serve_admitted(&mut server, *player, owner, IDLE_LIVENESS).await;
                drop(server);
                end
            },
            receive,
        ),
    )
    .await?;
    let reply = reply?;
    match end {
        ConnectionEnd::AdmittedThenLoggedOut(_) if kind == COMMAND_TYPE_LOGOUT_INTENT => {}
        ConnectionEnd::AdmittedThenDisconnected(next) if kind != COMMAND_TYPE_LOGOUT_INTENT => {
            *player = next
        }
        _ => {
            return Err(format!(
                "command {command_id} type {kind}: {end:?}, status {:?}",
                reply.0
            )
            .into());
        }
    }
    Ok(reply)
}

/// The only source of these bytes is the real dispatch future below. Keep them
/// in the test process so a file from any other build or invocation cannot
/// satisfy the replay. Only the admission acknowledgement is fixture framing.
async fn replay_opening(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    door: Door,
    target: &WorldObjectTarget,
) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("owner clock")?;
    let live = *player;
    let generation = live.continuity.connection_generation;
    let command_id = live.continuity.next_command_id;
    let payload = encode_use_intent(target).map_err(debug)?;
    let command = oteryn_protocol_oteryn::encode_client_command(
        generation,
        &ClientCommandValue {
            command_id,
            command_type: COMMAND_TYPE_USE_INTENT,
            payload: &payload,
        },
    )?;

    let (mut server, mut capture) = tokio::io::duplex(1 << 20);
    let mut join = Vec::new();
    let mut updates = Vec::new();
    let record = async move {
        loop {
            let frame = read_frame(&mut capture).await?;
            let envelope = crate::foundation::decode_wire_envelope(&frame)?;
            assert_eq!(envelope.connection_generation(), generation);
            let committed = envelope.message_type() == MessageType::SnapshotCommit;
            join.push(frame);
            if committed {
                break;
            }
        }
        write_frame(&mut capture, &command).await?;
        let mut result_seen = false;
        loop {
            let frame = read_frame(&mut capture).await?;
            let envelope = crate::foundation::decode_wire_envelope(&frame)?;
            assert_eq!(envelope.connection_generation(), generation);
            if envelope.message_type() == MessageType::CommandResult {
                let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
                assert!(!result_seen);
                assert_eq!(result.command_id, command_id);
                assert_eq!(result.status, CommandStatus::Accepted);
                assert_eq!(
                    decode_use_result(result.payload).map_err(debug)?,
                    UseDisposition::Committed
                );
                result_seen = true;
            }
            let map = is_map_delta(&envelope)?;
            updates.push(frame);
            if map {
                assert!(result_seen, "map delta must follow the matching USE result");
                return Ok::<_, Box<dyn std::error::Error>>((join, command, updates));
            }
        }
    };
    let (end, recorded) = tokio::time::timeout(
        Duration::from_secs(15),
        super::fixture::join_two(
            serve_admitted(&mut server, live, owner, IDLE_LIVENESS),
            record,
        ),
    )
    .await?;
    let (join, command, updates) = recorded?;
    let ConnectionEnd::AdmittedThenDisconnected(next) = end else {
        return Err(format!("M06 live capture ended {end:?}").into());
    };
    *player = next;

    let frames = DoorReplay {
        join: &join,
        command: &command,
        updates: &updates,
        payload: &payload,
    };
    for malformed in [false, true] {
        replay_door_frames(frames, door, target, live, malformed).await?;
    }
    Ok(())
}

fn is_map_delta(envelope: &oteryn_protocol_oteryn::WireEnvelopeView<'_>) -> TestResult<bool> {
    Ok(envelope.message_type() == MessageType::StateDelta
        && oteryn_protocol_oteryn::decode_state_delta(envelope.payload())?.domain_id
            == STATE_DOMAIN_WORLD_MAP_VIEW)
}

#[derive(Clone, Copy)]
struct DoorReplay<'a> {
    join: &'a [Vec<u8>],
    command: &'a [u8],
    updates: &'a [Vec<u8>],
    payload: &'a [u8],
}

async fn replay_door_frames(
    frames: DoorReplay<'_>,
    door: Door,
    target: &WorldObjectTarget,
    admitted: AdmittedSession,
    malformed: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::{ServerAcceptedValue, encode_server_accepted};
    // Transport framing for an already committed fixture admission. The
    // subsequent snapshot, command result and map delta remain server bytes.
    let accepted = encode_server_accepted(&ServerAcceptedValue {
        game_session_id: admitted.game_session_id,
        world_id: admitted.world_id,
        channel_id: admitted.channel_id,
        connection_generation: admitted.continuity.connection_generation,
        current_server_sequence: admitted.continuity.server_sequence,
        next_command_id: admitted.continuity.next_command_id,
        schema_revision: 1,
        selected_capabilities: admitted.continuity.selected_capabilities.as_slice(),
    })?;
    let (stream, mut peer) = tokio::io::duplex(1 << 20);
    let (checked, served) = tokio::time::timeout(
        Duration::from_secs(10),
        super::fixture::join_two(
            async {
                let mut session = Session::admit(
                    stream,
                    Admission {
                        appearance_items: None,
                        schema_revision: 1,
                        character_id: oteryn_protocol_oteryn::CharacterId::decode(&id(41))?,
                        admission_material: b"committed M06 fixture admission",
                        client_build_id: "m06-server-wire-replay",
                        supported_capabilities: CAPABILITIES,
                        deadline: Duration::from_secs(5),
                    },
                )
                .await?;
                assert_eq!(
                    session.join_snapshot().game_session_id,
                    admitted.game_session_id
                );
                assert!(
                    session.world_object_overlay().is_empty(),
                    "bundle doors use the map domain"
                );
                let before = session
                    .world_map_snapshot()
                    .ok_or("M06 captured map baseline")?;
                check_door_tile(&before, door, door.appearances[0], target.expected_revision)?;
                assert_eq!(
                    before.header.bundle_digest.as_slice(),
                    &target.placement[..32]
                );
                let result = session.world_context_use(frames.payload).await?;
                assert_eq!(result.status, CommandStatus::Accepted);
                assert_eq!(
                    decode_use_result(&result.payload).map_err(debug)?,
                    UseDisposition::Committed
                );
                if malformed {
                    assert!(matches!(
                        session.service_liveness(Duration::from_secs(2)).await,
                        Err(SessionError::Protocol(
                            oteryn_protocol_oteryn::FoundationProtocolError::StateRevisionMismatch
                        ))
                    ));
                    assert_eq!(session.world_map_snapshot().as_ref(), Some(&before));
                    assert!(
                        !session.take_events().iter().any(|event| matches!(
                            event,
                            oteryn_session::SessionEvent::WorldMap(_)
                        ))
                    );
                } else {
                    loop {
                        if session
                            .wait_for_events(Duration::from_secs(3))
                            .await?
                            .into_iter()
                            .any(|event| matches!(event, oteryn_session::SessionEvent::WorldMap(_)))
                        {
                            break;
                        }
                    }
                    let after = session
                        .world_map_snapshot()
                        .ok_or("M06 applied map delta")?;
                    check_door_tile(
                        &after,
                        door,
                        door.appearances[1],
                        target.expected_revision + 1,
                    )?;
                }
                Ok::<_, Box<dyn std::error::Error>>(())
            },
            async {
                let hello = read_frame(&mut peer).await?;
                assert_eq!(
                    crate::foundation::decode_wire_envelope(&hello)?.message_type(),
                    MessageType::ClientBootstrap
                );
                write_frame(&mut peer, &accepted).await?;
                for frame in frames.join {
                    write_frame(&mut peer, frame).await?;
                }
                assert_eq!(read_frame(&mut peer).await?, frames.command);
                for frame in frames.updates {
                    let envelope = crate::foundation::decode_wire_envelope(frame)?;
                    if malformed && is_map_delta(&envelope)? {
                        let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())?;
                        let invalid = oteryn_protocol_oteryn::encode_state_delta(
                            envelope.connection_generation(),
                            envelope.server_sequence(),
                            delta.domain_id,
                            delta.base_revision,
                            delta.new_revision,
                            delta.delta_type,
                            &[0xff],
                        )?;
                        write_frame(&mut peer, &invalid).await?;
                    } else {
                        write_frame(&mut peer, frame).await?;
                    }
                }
                Ok::<_, Box<dyn std::error::Error>>(())
            },
        ),
    )
    .await?;
    served?;
    checked
}

fn check_door_tile(
    map: &oteryn_protocol_oteryn::world_map::WorldMapViewSnapshot,
    door: Door,
    appearance: u16,
    object_revision: u64,
) -> TestResult {
    let cell = local(door.tile);
    let tile = map
        .tiles
        .iter()
        .find(|tile| {
            tile.position
                == ActorPosition {
                    x: cell.x,
                    y: cell.y,
                    floor: cell.floor,
                }
        })
        .ok_or("M06 door tile absent from client map")?;
    let mut entries = tile
        .items
        .iter()
        .filter(|item| matches!(item.origin, MapOrigin::BaseOrdinal { ordinal: 1, .. }));
    let entry = entries
        .next()
        .ok_or("M06 door placement absent from client map")?;
    assert!(entries.next().is_none());
    assert_eq!(entry.appearance_id, appearance);
    assert_eq!(
        entry.origin,
        MapOrigin::BaseOrdinal {
            ordinal: 1,
            object_revision
        }
    );
    Ok(())
}
