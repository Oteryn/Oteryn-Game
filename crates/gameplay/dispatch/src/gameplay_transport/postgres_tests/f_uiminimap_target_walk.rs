use super::autowalk_fixtures::{COIN, DOOR, at, bundle, pos, read, send};
use super::fixture::{Harness, debug, id, join_two, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::{Dependencies, TestResult, prepare_current_session, track};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::DurabilityRoot;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, serve_admitted,
};
use crate::map::boot::{BootPins, boot};
use crate::map::facts::ItemDefinition;
use oteryn_protocol_oteryn::target_move::{
    COMMAND_TYPE_TARGET_MOVE_INTENT, TargetMoveIntent, encode_target_move_intent,
};
use oteryn_protocol_oteryn::world_map::{
    STATE_DOMAIN_WORLD_MAP_VIEW, WorldMapViewSnapshot, decode_world_map_delta,
    decode_world_map_snapshot,
};
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use oteryn_protocol_oteryn::{
    CommandStatus, FoundationProtocolError, MessageType, decode_command_result,
    decode_protocol_error, decode_snapshot_chunk, decode_state_delta, decode_wire_envelope,
};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

#[test]
fn f_uiminimap_blocked_disconnected_outside_and_other_floor_targets_do_not_move() -> TestResult {
    run_walk_case(
        "f_uiminimap_blocked_disconnected_outside_and_other_floor_targets_do_not_move",
        Case::Refusals,
    )
}

#[test]
fn f_uiminimap_target_walk_replay_preserves_the_route_and_map_tracks_committed_steps() -> TestResult
{
    run_walk_case(
        "f_uiminimap_target_walk_replay_preserves_the_route_and_map_tracks_committed_steps",
        Case::Replay,
    )
}

#[test]
fn f_uiminimap_resume_recovers_committed_position_and_refuses_the_old_generation() -> TestResult {
    run_walk_case(
        "f_uiminimap_resume_recovers_committed_position_and_refuses_the_old_generation",
        Case::Reconnect,
    )
}

#[derive(Clone, Copy)]
enum Case {
    Refusals,
    Replay,
    Reconnect,
}

fn run_walk_case(name: &'static str, case: Case) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            scenario(case).map_err(|error| error.to_string())?;
            println!("POSTGRES_CASE_COMPLETED {name}");
            Ok::<_, String>(())
        })?
        .join()
        .unwrap_or_else(|failure| std::panic::resume_unwind(failure))?;
    Ok(())
}

fn scenario(case: Case) -> TestResult {
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "ui_minimap", true, false).await?;
        let recovery = if matches!(case, Case::Reconnect) {
            let recovery = RecoverySource::start(&h).await?;
            prepare_owned_session(&h).await?;
            Some(recovery)
        } else {
            prepare_current_session(&h).await?;
            None
        };
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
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
        let active = controller.active().ok_or("active generation")?;
        deps.room = pin.qualified_room().clone();
        let index = active
            .native_gameplay()
            .and_then(|native| native.item_index())
            .ok_or("item index")?;
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (mut bytes, mut pins) = bundle(
            reference(DOOR).ok_or("door ref")?.get() - 1,
            reference(COIN).ok_or("coin ref")?.get() - 1,
        )?;
        if matches!(case, Case::Replay) {
            bytes = snow_at_start(&bytes)?;
            pins.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
            seed_snowbunny_progress(&h).await?;
        }
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let world = boot(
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
        .map_err(debug)?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let frame = world.frame_binding_digest(deps.admitted.world_id);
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
                .ok_or("bundle combat view")?,
        );
        let channel_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            active.identity().server_artifact_digest(),
            active.identity().client_artifact_digest(),
            frame,
            world.map_revision_digest(),
            (1, 1, 7),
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
            channel_pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(deps.actor, at(1, 1))
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                deps.admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        deps.initialize(&owner).await;
        track(&owner, &deps)?;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("character fence")?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(active.identity().server_artifact_digest().as_slice())
            .bind(active.identity().client_artifact_digest().as_slice())
            .bind(frame.as_slice()).execute(&h.pool).await?;
        // This fixture serves an already-positioned session. Supply the empty
        // equipment owner row that fresh entry normally creates before movement.
        sqlx::query(
            "INSERT INTO game_character_equipment_state(character_id, revision)
             VALUES (encode($1,'hex')::uuid, 1) ON CONFLICT DO NOTHING",
        )
        .bind(id(41).as_slice())
        .execute(&h.pool)
        .await?;
        h.root.await_ready().await?;
        h.root
            .read_movement_equipment(
                &authority,
                &h.node,
                &fence,
                active.identity().server_artifact_digest(),
            )
            .await
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 13, 15, 18, 31, 64, 605],
        )
        .ok_or("target walk and map capabilities")?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let client_flow = async {
            let result = match case {
                Case::Refusals => refuse_targets(&mut client).await,
                Case::Replay => walk_and_replay(&mut client).await,
                Case::Reconnect => disconnect_after_first_step(&mut client).await,
            };
            client.shutdown().await?;
            result
        };
        let serving = async {
            let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
            drop(server);
            end
        };
        let end = serve_with_maintenance(&owner, serving, client_flow).await?;
        let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
            return Err(format!("unexpected connection end {end:?}").into());
        };
        let destination = match case {
            Case::Refusals => at(1, 1),
            Case::Replay => at(6, 4),
            Case::Reconnect => at(1, 2),
        };
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .borrow_movement_position()
                .read(deps.actor)
                .map_err(debug)?
                .position(),
            destination
        );
        if matches!(case, Case::Reconnect) {
            resume_and_fence(&owner, ended).await?;
        }
        h.root.await_ready().await?;
        assert_eq!(owner.write_due_last_positions(true).await, 0);
        let saved: (i32, i32, i16) = sqlx::query_as(
            "SELECT tile_x,tile_y,tile_floor FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid",
        ).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(saved, (destination.x, destination.y, destination.floor));
        if matches!(case, Case::Replay) {
            assert_one_snowbunny_grant(&h).await?;
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

fn snow_at_start(bytes: &[u8]) -> TestResult<Vec<u8>> {
    use oteryn_world_bundle::writer::{self, Family};
    let mut bundle = writer::read(bytes)?;
    let mut snow = bundle
        .manifest
        .palette
        .first()
        .ok_or("grass palette entry")?
        .clone();
    snow.key = "oteryn:terrain.tibia.i799".into();
    snow.id = bundle
        .manifest
        .palette
        .iter()
        .filter(|entry| entry.family == Family::Terrain)
        .map(|entry| entry.id)
        .max()
        .ok_or("terrain palette")?
        + 1;
    let palette = u32::try_from(bundle.manifest.palette.len())?;
    bundle.manifest.palette.push(snow);
    let start = bundle
        .sectors
        .iter_mut()
        .flat_map(|sector| &mut sector.tiles)
        .find(|tile| tile.x == 1 && tile.y == 1)
        .ok_or("start tile")?;
    start.items.first_mut().ok_or("start ground")?.palette = palette;
    Ok(writer::write(
        &bundle.manifest,
        &bundle.sectors,
        &bundle.spawns,
    )?)
}

async fn seed_snowbunny_progress(h: &Harness) -> TestResult {
    use crate::durability::account_achievement::{SNOWBUNNY_KEY, SNOWBUNNY_TOTAL};
    // Crystal 201189f8 data/scripts/movements/snow.lua:18-20
    // counts departing a snow tile toward the Snowbunny achievement.
    sqlx::query(
        "INSERT INTO game_character_achievement_progress(character_id, achievement_key, progress)
         VALUES (encode($1,'hex')::uuid, $2, $3)",
    )
    .bind(id(41).as_slice())
    .bind(SNOWBUNNY_KEY)
    .bind(i64::from(SNOWBUNNY_TOTAL - 1))
    .execute(&h.pool)
    .await?;
    Ok(())
}

async fn assert_one_snowbunny_grant(h: &Harness) -> TestResult {
    use crate::durability::account_achievement::{SNOWBUNNY_KEY, SNOWBUNNY_TOTAL};
    let progress: i64 = sqlx::query_scalar(
        "SELECT progress FROM game_character_achievement_progress
         WHERE character_id = encode($1,'hex')::uuid AND achievement_key = $2",
    )
    .bind(id(41).as_slice())
    .bind(SNOWBUNNY_KEY)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(progress, i64::from(SNOWBUNNY_TOTAL));
    let grants: (i64, i64) = sqlx::query_as(
        "SELECT
            (SELECT count(*) FROM game_account_achievement_grant_requests
             WHERE character_id = encode($1,'hex')::uuid AND achievement_key = $2
               AND source_kind = 'oteryn:snow-footprint'),
            (SELECT count(*) FROM game_account_achievements
             WHERE account_id = encode($3,'hex')::uuid AND achievement_key = $2)",
    )
    .bind(id(41).as_slice())
    .bind(SNOWBUNNY_KEY)
    .bind(id(40).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(grants, (1, 1));
    Ok(())
}

fn tile(x: i32, y: i32, floor: i16) -> ActorPosition {
    ActorPosition { x, y, floor }
}

async fn snapshot(client: &mut DuplexStream) -> TestResult<(u64, WorldMapViewSnapshot)> {
    let mut map = None;
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if matches!(
            envelope.message_type(),
            MessageType::SnapshotBegin | MessageType::SnapshotChunk | MessageType::SnapshotCommit
        ) {
            capture(envelope.connection_generation(), 0, 0, &frame);
        }
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                    if domain.domain_id == STATE_DOMAIN_WORLD_MAP_VIEW {
                        map = Some((
                            domain.revision,
                            decode_world_map_snapshot(domain.payload).map_err(debug)?,
                        ));
                    }
                }
            }
            MessageType::SnapshotCommit => {
                return map.ok_or_else(|| "missing committed map".into());
            }
            _ => {}
        }
    }
}

async fn expect_result(
    client: &mut DuplexStream,
    id: u64,
    status: CommandStatus,
    disposition: u8,
) -> TestResult {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            capture(envelope.connection_generation(), 1, 0, &frame);
            let result = decode_command_result(envelope.payload())?;
            assert_eq!(
                (result.command_id, result.status, result.payload),
                (id, status, &[8, disposition][..])
            );
            return Ok(());
        }
        assert_ne!(
            envelope.message_type(),
            MessageType::StateDelta,
            "unexpected movement before receipt"
        );
    }
}

async fn refuse_targets(client: &mut DuplexStream) -> TestResult {
    let (_, map) = snapshot(client).await?;
    assert_eq!(map.header.origin, tile(1, 1, 7));
    for (offset, target) in [
        tile(3, 1, 7),  // Wall in the fixture.
        tile(12, 2, 7), // Walkable tile behind the full-height barrier.
        tile(-1, 1, 7), // Outside the world coordinate bounds.
        tile(1, 2, 6),  // Adjacent in XY, different floor.
    ]
    .into_iter()
    .enumerate()
    {
        let id = u64::try_from(offset)? + 1;
        let wire = encode_target_move_intent(TargetMoveIntent::Walk(target)).map_err(debug)?;
        send(client, id, COMMAND_TYPE_TARGET_MOVE_INTENT, &wire).await?;
        expect_result(client, id, CommandStatus::Accepted, 2).await?;
        use oteryn_protocol_oteryn::tutorial_notices::{
            STATE_DOMAIN_TUTORIAL_NOTICES, TutorialNotice, decode_tutorial_notice,
        };
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        assert_eq!(envelope.message_type(), MessageType::StateDelta);
        let delta = decode_state_delta(envelope.payload())?;
        assert_eq!(delta.domain_id, STATE_DOMAIN_TUTORIAL_NOTICES);
        assert_eq!(
            decode_tutorial_notice(delta.payload).map_err(debug)?,
            TutorialNotice::StatusText("There is no way.".into())
        );
    }
    // A valid STOP acts as an ingress barrier after the last refusal.
    send(
        client,
        5,
        COMMAND_TYPE_TARGET_MOVE_INTENT,
        &encode_target_move_intent(TargetMoveIntent::Stop).map_err(debug)?,
    )
    .await?;
    expect_result(client, 5, CommandStatus::Accepted, 1).await
}

async fn walk_and_replay(client: &mut DuplexStream) -> TestResult {
    let (mut revision, map) = snapshot(client).await?;
    let mut header = map.header;
    assert_eq!(header.origin, tile(1, 1, 7));
    let destination = tile(6, 4, 7);
    let wire = encode_target_move_intent(TargetMoveIntent::Walk(destination)).map_err(debug)?;
    send(client, 1, COMMAND_TYPE_TARGET_MOVE_INTENT, &wire).await?;
    send(client, 1, COMMAND_TYPE_TARGET_MOVE_INTENT, &wire).await?;
    expect_result(client, 1, CommandStatus::Accepted, 1).await?;
    let mut replayed = false;
    let mut actor_position = header.origin;
    while !replayed || header.origin != destination {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::CommandResult => {
                let result = decode_command_result(envelope.payload())?;
                assert!(!replayed);
                assert_eq!(
                    (result.command_id, result.status, result.payload),
                    (1, CommandStatus::DuplicateReplay, &[8, 1][..])
                );
                replayed = true;
            }
            MessageType::StateDelta => {
                let delta = decode_state_delta(envelope.payload())?;
                if delta.domain_id == 1 {
                    actor_position = decode_actor_position(delta.payload)?;
                }
                if delta.domain_id == STATE_DOMAIN_WORLD_MAP_VIEW {
                    assert_eq!(
                        (delta.base_revision, delta.new_revision),
                        (revision, revision + 1)
                    );
                    let map = decode_world_map_delta(&header, delta.payload).map_err(debug)?;
                    let (from, to) = (header.origin, map.header.origin);
                    assert_eq!(
                        to, actor_position,
                        "map origin must track the authoritative actor"
                    );
                    assert_eq!(from.floor, to.floor);
                    assert_eq!(from.x.abs_diff(to.x) + from.y.abs_diff(to.y), 1);
                    assert!(
                        !(to.x == 3 && to.y <= 2),
                        "map went through the fixture wall"
                    );
                    header = map.header;
                    revision = delta.new_revision;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

async fn disconnect_after_first_step(client: &mut DuplexStream) -> TestResult {
    let (_, map) = snapshot(client).await?;
    assert_eq!(map.header.origin, tile(1, 1, 7));
    let wire = encode_target_move_intent(TargetMoveIntent::Walk(tile(1, 5, 7))).map_err(debug)?;
    send(client, 1, COMMAND_TYPE_TARGET_MOVE_INTENT, &wire).await?;
    expect_result(client, 1, CommandStatus::Accepted, 1).await?;
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(envelope.payload())?;
            if delta.domain_id == 1 {
                capture(envelope.connection_generation(), 1, 1, &frame);
                assert_eq!(decode_actor_position(delta.payload)?, tile(1, 2, 7));
                // The commit reached the spatial stream. Drop the map update for the
                // same step and disconnect while later route steps are still queued.
                return Ok(());
            }
        }
    }
}

fn decode_actor_position(payload: &[u8]) -> TestResult<ActorPosition> {
    let delta = oteryn_protocol_oteryn::world_spatial_entities::decode_world_spatial_entities_delta_with_item_handles(payload).map_err(debug)?;
    Ok(delta.actor_position)
}

async fn resume_and_fence(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    ended: AdmittedSession,
) -> TestResult<AdmittedSession> {
    assert_eq!(
        owner
            .lose_control_for_cause(ended, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let supported = ended.continuity.selected_capabilities.as_slice();
    let token = RecoverySource::token(81)?;
    let resumed = resume_same_session(owner, ended.game_session_id, &token, 81, supported).await?;
    assert_eq!(resumed.runtime_actor, ended.runtime_actor);
    assert_eq!(resumed.continuity.connection_generation, 2);
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let driving = async {
        let (_, map) = snapshot(&mut client).await?;
        assert_eq!(map.header.origin, tile(1, 2, 7));
        // send() frames commands with generation 1. A new command ID and a
        // reachable target distinguish fencing from replay and route refusal.
        let wire =
            encode_target_move_intent(TargetMoveIntent::Walk(tile(1, 4, 7))).map_err(debug)?;
        send(
            &mut client,
            resumed.continuity.next_command_id,
            COMMAND_TYPE_TARGET_MOVE_INTENT,
            &wire,
        )
        .await?;
        client.shutdown().await?;
        let frame = read(&mut client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        assert_eq!(envelope.message_type(), MessageType::ProtocolError);
        assert_eq!(
            decode_protocol_error(envelope.payload())?.error_code,
            FoundationProtocolError::StaleConnectionGeneration as u32
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let serving = async {
        let end = serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let end = serve_with_maintenance(owner, serving, driving).await?;
    let ConnectionEnd::AdmittedThenClosed(
        current,
        FoundationProtocolError::StaleConnectionGeneration,
    ) = end
    else {
        return Err(format!("unexpected replacement connection end {end:?}").into());
    };
    assert_eq!(
        current.continuity.next_command_id,
        resumed.continuity.next_command_id
    );
    Ok(current)
}

async fn serve_with_maintenance(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    server: impl Future<Output = ConnectionEnd>,
    client: impl Future<Output = TestResult>,
) -> TestResult<ConnectionEnd> {
    let connection = join_two(
        DurabilityRoot::with_holder_owner(server),
        DurabilityRoot::with_holder_owner(client),
    );
    // The live node services holder demand while a connection is in a step.
    tokio::select! {
        outcome = tokio::time::timeout(Duration::from_secs(30), connection) => {
            let (end, result) = outcome?;
            result?;
            Ok(end)
        }
        maintenance = super::item_craft_fixtures::maintain_ready(owner) => {
            maintenance?;
            Err("durability maintenance ended before the connection".into())
        }
    }
}

fn capture(generation: u64, domain: u32, revision: u64, payload: &[u8]) {
    if std::env::var_os("F_UIMINIMAP_CAPTURE").is_some() {
        use std::fmt::Write;
        let mut hex = String::new();
        for byte in payload {
            let _ = write!(hex, "{byte:02x}");
        }
        eprintln!("UI_MINIMAP_CAPTURE {generation} {domain} {revision} {hex}");
    }
}
