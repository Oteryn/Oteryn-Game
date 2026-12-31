//! One process that owns two Channels of a World: one durability root, one node registration and
//! one source custody, with Channel 43 at ownership generation 1 and Channel 44 at generation 2.
use super::chat_world_fixture::{self as world_fixture, RECIPIENT_CHANNEL, RECIPIENT_SESSION};
use super::death_ml_loss_composed_fixtures::current_fence;
use super::fixture::{Harness, debug, id, join_two, registered_node};
use super::full_world_support::{position, relogin_into};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_last_position::{
    LastPositionCell, LastPositionRecord, LastPositionWrite, StoredLastPosition,
};
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::durability::owner_watch::OwnerStanding;
use crate::durability::runtime_scope_assignment::AssignmentState;
use crate::foundation::{
    ChannelContentPin, ChannelId, ChannelRuntimeV1, GameSessionId, MovementLocalPosition,
    RuntimeScopeRefV1, ScopeOwnershipGeneration, WorldId,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
use oteryn_protocol_oteryn::channel_switch as wire;
use oteryn_protocol_oteryn::world_spatial::StepDirection::{self, East, West};
use oteryn_protocol_oteryn::{self as protocol, CommandStatus};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Mutex;

fn routed(
    name: &'static str,
    scenario: impl AsyncFnOnce(&Harness) -> TestResult + Send + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        super::reset();
        eprintln!("POSTGRES_STARTED {name}");
        Harness::create_with_admission_seed(admin, name, true, false)
            .await?
            .run_clean(scenario)
            .await?;
        eprintln!("POSTGRES_COMPLETED {name}");
        Ok(())
    })
}

fn world_id() -> TestResult<WorldId> {
    WorldId::decode(&id(42)).map_err(debug)
}

fn channel_id(seed: u8) -> TestResult<ChannelId> {
    ChannelId::decode(&id(seed)).map_err(debug)
}

fn scope(seed: u8) -> TestResult<RuntimeScopeRefV1> {
    Ok(RuntimeScopeRefV1::channel(world_id()?, channel_id(seed)?))
}

fn generation(value: u64) -> TestResult<ScopeOwnershipGeneration> {
    ScopeOwnershipGeneration::new(value).map_err(debug)
}

fn game_session(seed: u8) -> TestResult<GameSessionId> {
    GameSessionId::decode(&id(seed)).map_err(debug)
}

#[test]
fn one_node_owns_and_proves_two_channels_postgres() -> TestResult {
    routed("one_node_two_owners", async |h| {
        let _custody = RecoverySource::start(h).await?;
        prepare_owned_session(h).await?;
        let _second = world_fixture::admit_second_channel(h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;

        for (channel, owned) in [(43, 1), (RECIPIENT_CHANNEL, 2)] {
            let assignment = h
                .root
                .read_runtime_scope_assignment(scope(channel)?)
                .await
                .map_err(debug)?
                .ok_or("assignment")?;
            assert_eq!(assignment.state, AssignmentState::Assigned);
            assert_eq!(assignment.holder, Some(h.node.fact()));
            assert_eq!(assignment.ownership_generation, owned);
        }
        let registrations: i64 = sqlx::query_scalar("SELECT count(*) FROM game_node_registrations")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(
            registrations, 1,
            "one node registration serves both Channels"
        );
        let custody: Vec<Vec<u8>> = sqlx::query_scalar(
            "SELECT uuid_send(custody_node_id) FROM game_durability_native_source_registration",
        )
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(custody, [h.node.fact().node_id().as_bytes().to_vec()]);

        // Both proofs run at the same time. Held also requires the published readiness.
        let sessions = [game_session(50)?, game_session(RECIPIENT_SESSION)?];
        let watch = |channel, owned, session: usize| {
            let (root, node, authority) = (&h.root, &h.node, &authority);
            async move {
                root.read_owner_watch(
                    authority,
                    node,
                    scope(channel)?,
                    generation(owned)?,
                    &sessions[session..=session],
                )
                .await
                .map_err(debug)
            }
        };
        let (first, second) = join_two(watch(43, 1, 0), watch(RECIPIENT_CHANNEL, 2, 1)).await;
        for (proof, owned) in [(first?, 1), (second?, 2)] {
            assert_eq!(proof.standing, OwnerStanding::Held);
            let [session] = proof.sessions.as_slice() else {
                return Err("one watched session".into());
            };
            assert!(!session.ended);
            let identity = session.identity.ok_or("current session identity")?;
            assert_eq!(identity.scope_ownership_generation, owned);
        }
        // Holding both Channels does not make a generation of one valid for the other.
        assert_ne!(
            watch(43, 2, 0).await?.standing,
            OwnerStanding::Held,
            "Channel 43 has no generation 2"
        );
        assert_eq!(
            watch(RECIPIENT_CHANNEL, 1, 1).await?.standing,
            OwnerStanding::Replaced
        );
        Ok(())
    })
}

#[derive(Clone, Copy)]
enum Case {
    Fences,
    SecondOwnerReplaced,
}

#[test]
fn players_of_both_channels_step_and_save_under_their_own_generation_postgres() -> TestResult {
    routed("one_node_two_saves", async |h| {
        live_channels(h, Case::Fences).await
    })
}

#[test]
fn replacing_the_second_channel_owner_leaves_the_first_channel_writing_postgres() -> TestResult {
    routed("one_node_replace_second", async |h| {
        live_channels(h, Case::SecondOwnerReplaced).await
    })
}

/// Characters 41 and 101 on the plain row (2..=5, 0, 8) of Channels 43 and 44.
async fn live_channels(h: &Harness, case: Case) -> TestResult {
    let recovery = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    let mut second = world_fixture::admit_second_channel(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = world_id()?;
    let (here, there) = (channel_id(43)?, channel_id(RECIPIENT_CHANNEL)?);
    let (controller, content) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let active = controller.active().ok_or("active generation")?;
    let (map_bytes, map_pins) = teleport_bundle();
    let map_pins = floor_pins(map_pins);
    let boot = |channel| {
        crate::map::boot::boot(&map_bytes, &map_pins, world, channel, floor_items).map_err(debug)
    };
    let (first_map, second_map) = (boot(here)?, boot(there)?);
    let room = content.qualified_room();
    let first_cells = first_map
        .movement_cells(room.movement_cells())
        .map_err(debug)?;
    let second_cells = second_map
        .movement_cells(room.movement_cells())
        .map_err(debug)?;
    let frame = first_map.frame_binding_digest(world);
    let pin = || {
        ChannelContentPin::from_activation(
            world,
            content.activation_sequence(),
            content.identity().server_artifact_digest(),
            content.identity().client_artifact_digest(),
            frame,
            first_map.map_revision_digest(),
            (3, 0, 8),
        )
    };
    let first = Dependencies::with_content(
        pin(),
        room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    // Channel 44's runtime binds its own committed assignment, on the same node.
    let assignment = h
        .root
        .read_runtime_scope_assignment(scope(RECIPIENT_CHANNEL)?)
        .await
        .map_err(debug)?
        .ok_or("second assignment")?;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        there,
        h.node.fact().node_id(),
        h.node.fact().registration_revision(),
        assignment.ownership_generation,
        assignment.source_revision,
        &assignment.decision_identity,
        2,
        pin(),
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(second.admitted.game_session_id)
        .map_err(debug)?;
    second.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    second.admitted.runtime_actor = Some(second.actor);
    second.runtime = Mutex::new(runtime);
    second.room = room.clone();
    let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
        scope(RECIPIENT_CHANNEL)?,
        generation(assignment.ownership_generation)?,
        crate::world_runtime::ReferenceContentGeneration::from_content(room.door())
            .map_err(debug)?,
    );
    second.door = Mutex::new(
        crate::world_runtime::bind_native_entry_door(
            room.door(),
            &door_fence,
            scope(RECIPIENT_CHANNEL)?,
            generation(assignment.ownership_generation)?,
        )
        .map_err(debug)?,
    );

    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for character in [41, world_fixture::RECIPIENT] {
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING")
            .bind(id(character).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid) ON CONFLICT DO NOTHING")
            .bind(id(character).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    for channel in [here, there] {
        record_activation(
            h,
            channel,
            active.identity().server_artifact_digest(),
            active.identity().client_artifact_digest(),
            frame,
        )
        .await?;
    }

    let mut first_owner = first.owner(h, &authority);
    first_owner.active_generation = controller.active();
    first_owner.movement_cells = (&first_cells).into();
    first_owner.evidence = &recovery.evidence;
    let mut second_owner = second.owner_from(&h.root, &h.node, &authority);
    second_owner.active_generation = controller.active();
    second_owner.movement_cells = (&second_cells).into();
    second_owner.evidence = &recovery.evidence;
    let first_fence = enter(&first_owner, &first).await?;
    let second_fence = enter(&second_owner, &second).await?;
    assert_eq!(first_fence.runtime_scope, scope(43)?);
    assert_eq!(first_fence.scope_ownership_generation, generation(1)?);
    assert_eq!(second_fence.runtime_scope, scope(RECIPIENT_CHANNEL)?);
    assert_eq!(second_fence.scope_ownership_generation, generation(2)?);

    // Each player steps on its own Channel, and the periodic writer saves the new cell.
    let first_saved = step_and_save(&mut first_owner, &first, first_fence, East, 4).await?;
    let second_saved = step_and_save(&mut second_owner, &second, second_fence, West, 2).await?;
    assert_eq!(
        stored(&first_owner, first_fence).await?,
        first_saved,
        "the save of Channel 44 does not touch the player of Channel 43"
    );

    match case {
        Case::Fences => {
            for (owner, fence, other, saved) in [
                (&first_owner, first_fence, second_fence, first_saved),
                (&second_owner, second_fence, first_fence, second_saved),
            ] {
                let foreign_generation = CurrentCharacterGameplayFence {
                    scope_ownership_generation: other.scope_ownership_generation,
                    ..fence
                };
                let foreign_channel = CurrentCharacterGameplayFence {
                    runtime_scope: other.runtime_scope,
                    ..foreign_generation
                };
                for refused in [foreign_generation, foreign_channel] {
                    refuse_write(owner, refused, fence, saved).await?;
                }
                // The same write commits under the player's own Channel generation.
                let (sequence, record) = next_write(saved);
                assert_eq!(
                    h.root
                        .write_character_last_position(&authority, &h.node, fence, sequence, record)
                        .await
                        .map_err(debug)?,
                    LastPositionWrite::Written
                );
                assert_eq!(stored(owner, fence).await?.record, record);
            }
        }
        Case::SecondOwnerReplaced => {
            let successor = registered_node(&h.root, 2).await?;
            let receipt =
                world_fixture::replace_owner(h, scope(RECIPIENT_CHANNEL)?, &successor, 84).await?;
            assert_eq!(receipt.assignment.holder, Some(successor.fact()));
            assert_eq!(receipt.assignment.ownership_generation, 3);

            assert!(prove(&second_owner).await?, "Channel 44 has a successor");
            assert!(second_owner.states.owner_copies.holds());
            assert!(!step(&mut second_owner, &second, East).await);
            let (sequence, record) = next_write(second_saved);
            assert!(matches!(
                h.root
                    .write_character_last_position(
                        &authority,
                        &h.node,
                        second_fence,
                        sequence,
                        record
                    )
                    .await,
                Err(CharacterProgressionError::AuthorityRejected)
            ));
            let kept: i64 = sqlx::query_scalar(
                "SELECT tile_x::bigint FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid",
            )
            .bind(id(world_fixture::RECIPIENT).as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(kept, 2);

            // Channel 43 keeps its proof, its steps and its writes.
            assert!(!prove(&first_owner).await?, "Channel 43 has no successor");
            assert!(!first_owner.states.owner_copies.holds());
            assert!(step(&mut first_owner, &first, West).await);
            save_positions(&first_owner).await?;
            let after = stored(&first_owner, first_fence).await?;
            assert_eq!(after.record.cell.x, 3);
            assert!(after.key > first_saved.key);
        }
    }
    Ok(())
}

async fn record_activation(
    h: &Harness,
    channel: ChannelId,
    server_artifact_digest: [u8; 32],
    client_artifact_digest: [u8; 32],
    frame_binding_digest: [u8; 32],
) -> TestResult {
    let world = world_id()?;
    sqlx::query("INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation) VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
    assert!(
        h.root
            .record_content_activation(
                &crate::durability::content_activation::ContentActivationRequest {
                    world_id: world,
                    channel_id: channel,
                    activation_sequence: 1,
                    previous_sequence: None,
                    server_artifact_digest,
                    client_artifact_digest,
                    frame_binding_digest,
                }
            )
            .await?
    );
    Ok(())
}

/// Places the admitted player at the entry cell with its current durable fence.
async fn enter(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult<CurrentCharacterGameplayFence> {
    let session = deps.admitted.game_session_id;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let fence = current_fence(owner, session).await?;
    deps.bind_lease(fence.item_fence()).await?;
    owner.states.command_ingress.admit(session);
    deps.initialize(owner).await;
    assert!(owner.track_restored(session, deps.actor, &AdmissionPosition::FirstLogin, fence));
    Ok(fence)
}

async fn step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    direction: StepDirection,
) -> bool {
    owner.clock_origin -= Duration::from_secs(3);
    owner
        .ordinary_paced_step(
            deps.actor,
            deps.admitted.game_session_id,
            direction,
            None,
            None,
        )
        .await
        .0
        .moved_to
        .is_some()
}

async fn step_and_save(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    fence: CurrentCharacterGameplayFence,
    direction: StepDirection,
    x: i32,
) -> TestResult<StoredLastPosition> {
    assert!(step(owner, deps, direction).await);
    assert_eq!(
        position(owner, deps.actor).await?,
        MovementLocalPosition { x, y: 0, floor: 8 }
    );
    save_positions(owner).await?;
    let saved = stored(owner, fence).await?;
    assert_eq!((saved.record.cell.x, saved.record.cell.y), (x, 0));
    assert_eq!(
        saved.key.character_lease_generation,
        fence.character_lease_generation
    );
    Ok(saved)
}

/// The periodic writer leaves a cell due while another pass holds the root and tries again.
async fn save_positions(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    tokio::time::timeout(Duration::from_secs(10), async {
        while owner.write_due_last_positions(true).await != 0 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await?;
    Ok(())
}

async fn stored(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterGameplayFence,
) -> TestResult<StoredLastPosition> {
    Ok(owner
        .root
        .read_character_last_position(owner.character, owner.holder, fence)
        .await
        .map_err(debug)?
        .ok_or("saved position")?)
}

/// A later write of the same session to another cell of the row.
fn next_write(saved: StoredLastPosition) -> (u64, LastPositionRecord) {
    let cell = LastPositionCell {
        x: 5,
        ..saved.record.cell
    };
    (
        saved.key.write_sequence + 1,
        LastPositionRecord {
            cell,
            ..saved.record
        },
    )
}

async fn refuse_write(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    refused: CurrentCharacterGameplayFence,
    own: CurrentCharacterGameplayFence,
    saved: StoredLastPosition,
) -> TestResult {
    let (sequence, record) = next_write(saved);
    let outcome = owner
        .root
        .write_character_last_position(owner.character, owner.holder, refused, sequence, record)
        .await;
    assert!(
        matches!(outcome, Err(CharacterProgressionError::AuthorityRejected)),
        "{outcome:?}"
    );
    assert_eq!(stored(owner, own).await?, saved);
    Ok(())
}

/// One proof read, as each Channel makes once per second; true when a successor owns it.
async fn prove(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult<bool> {
    let (scope, generation) = {
        let runtime = owner.runtime.lock().await;
        let binding = runtime.binding();
        (binding.runtime_scope(), binding.scope_generation())
    };
    owner.prove_owner(scope, generation).await.map_err(debug)
}

/// Sends 6248 through the real connection; the command status and the switch status payload.
async fn request_switch(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    target: [u8; 16],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let frame = protocol::encode_client_command(
        admitted.continuity.connection_generation,
        &protocol::ClientCommandValue {
            command_id: admitted.continuity.next_command_id,
            command_type: wire::COMMAND_TYPE_CHANNEL_SWITCH_REQUEST,
            payload: &wire::encode_request(target),
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    client.shutdown().await?;
    // The caller checks the durable session, so a refused switch still shows its lock.
    let _ = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
    drop(server);
    let mut bytes = Vec::new();
    client.read_to_end(&mut bytes).await?;
    let mut rest = bytes.as_slice();
    while let Some((length, tail)) = rest.split_first_chunk::<4>() {
        let length = usize::try_from(u32::from_be_bytes(*length))?;
        let envelope =
            protocol::decode_wire_envelope(tail.get(..length).ok_or("frame")?).map_err(debug)?;
        if envelope.message_type() == protocol::MessageType::CommandResult {
            let reply = protocol::decode_command_result(envelope.payload()).map_err(debug)?;
            return Ok((reply.status, reply.payload.to_vec()));
        }
        rest = &tail[length..];
    }
    Err("missing command result".into())
}

/// A backpack with two life rings on Character 41.
async fn seed_backpack(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (item, key) in [
        (70, "oteryn:item.tibia.i2854"),
        (90, "oteryn:item.tibia.i3052"),
        (94, "oteryn:item.tibia.i3052"),
    ] {
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'fixture-1',1,1,encode($4,'hex')::uuid)")
            .bind(id(item).as_slice()).bind(id(42).as_slice()).bind(key).bind(id(item + 1).as_slice()).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(42).as_slice()).bind(id(72).as_slice()).execute(&mut *tx).await?;
    for (ordinal, item) in [(1, 90), (2, 94)] {
        sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,encode($6,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(item).as_slice()).bind(id(42).as_slice()).bind(ordinal).bind(id(item + 2).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Every item row and placement of the database and the progress of Character 41, as text.
async fn possessions(h: &Harness) -> TestResult<(Vec<String>, String)> {
    let items = sqlx::query_scalar(
        "SELECT r FROM (SELECT 'item '||row_to_json(i)::text AS r FROM game_item_instances i \
         UNION ALL SELECT 'slot '||row_to_json(s)::text FROM game_item_container_slots s \
         UNION ALL SELECT 'entry '||row_to_json(e)::text FROM game_item_container_entries e) q ORDER BY r",
    )
    .fetch_all(&h.pool)
    .await?;
    let progress = sqlx::query_scalar(
        "SELECT level::text||':'||total_experience::text FROM game_character_progression_state \
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    Ok((items, progress))
}

/// The unfinished sessions of Character 41: session and Channel.
async fn live_sessions(h: &Harness) -> TestResult<Vec<(Vec<u8>, Vec<u8>)>> {
    Ok(sqlx::query_as(
        "SELECT uuid_send(game_session_id),uuid_send(runtime_scope_channel_id) \
         FROM game_durability_reconnect_sessions \
         WHERE character_id=encode($1,'hex')::uuid AND session_state<>3",
    )
    .bind(id(41).as_slice())
    .fetch_all(&h.pool)
    .await?)
}

#[test]
fn a_player_switches_between_two_channels_of_one_node_postgres() -> TestResult {
    routed("one_node_switch", async |h| {
        let source_request = prepare_current_session(h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let first = Dependencies::new()?;
        let world = first.admitted.world_id;
        let (bytes, bundle_pins) = crate::map::boot::tests::bundle();
        let base = crate::map::load(&bytes, &bundle_pins).map_err(debug)?;
        let boot_pins = crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: bundle_pins,
            start: crate::map::overlay::TilePos {
                x: 1,
                y: 0,
                floor: -7,
            },
        };
        let map_for = |channel| {
            crate::map::boot::boot(
                &bytes,
                &boot_pins,
                world,
                channel,
                crate::map::boot::tests::items,
            )
            .map_err(debug)
        };
        let source_map = map_for(first.admitted.channel_id)?;
        let cells = source_map
            .movement_cells(first.room.movement_cells())
            .map_err(debug)?;
        let logout_cell = MovementLocalPosition {
            x: 1,
            y: 0,
            floor: 7,
        };
        let pin = |start_x| {
            ChannelContentPin::from_activation(
                world,
                1,
                cells.scope().generation_digest,
                [2; 32],
                source_map.frame_binding_digest(world),
                source_map.map_revision_digest(),
                (start_x, logout_cell.y, logout_cell.floor),
            )
        };
        first
            .runtime
            .lock()
            .await
            .replace_encounter_fixture_content(pin(logout_cell.x));
        let mut owner = first.owner(h, &authority);
        owner.movement_cells = (&cells).into();
        let mut admitted = first.admitted;
        let (placement, fence, decided) = Box::pin(owner.initialize_first_entry(
            &source_request,
            admitted.game_session_id,
            source_request.operation().authorization.transport,
            first.actor,
        ))
        .await;
        assert_eq!(placement, FirstEntryOutcome::Positioned);
        admitted.first_entry = placement;
        admitted.item_fence = fence;
        let source_fence = current_fence(&owner, admitted.game_session_id).await?;
        assert!(owner.track_restored(
            admitted.game_session_id,
            first.actor,
            &decided.ok_or("source placement")?,
            source_fence,
        ));
        let second = world_fixture::admit_second_channel(h).await?;
        seed_backpack(h).await?;
        let before = possessions(h).await?;
        assert!(before.0.len() >= 6, "three items, one slot and two entries");
        // The fixture entered long enough ago that no fresh-login fight block holds.
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_secs(120))
            .ok_or("clock")?;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[wire::CAPABILITY_CHANNEL_SWITCH_V1],
        )
        .ok_or("CHANNEL_SWITCH_V1 selection")?;
        let there = id(RECIPIENT_CHANNEL);
        assert_eq!(
            live_sessions(h).await?,
            [(id(50).to_vec(), id(43).to_vec())]
        );

        let (status, switched) = request_switch(&owner, admitted, there).await?;
        assert_eq!(
            (status, wire::decode_status(&switched)),
            (CommandStatus::Accepted, Some(wire::SwitchStatus::READY))
        );
        assert!(live_sessions(h).await?.is_empty(), "the safe exit ended it");
        assert_eq!(possessions(h).await?, before);

        // The fresh admission on Channel 44 of the same node is the switch.
        let (entered, request) = relogin_into(
            h,
            id(41),
            id(40),
            id(111),
            Some(channel_id(RECIPIENT_CHANNEL)?),
        )
        .await?;
        let mut destination = second.owner_from(&h.root, &h.node, &authority);
        let destination_map = map_for(second.admitted.channel_id)?;
        let destination_cells = destination_map
            .movement_cells(second.room.movement_cells())
            .map_err(debug)?;
        destination.movement_cells = (&destination_cells).into();
        let actor = {
            let mut runtime = second.runtime.lock().await;
            runtime.replace_encounter_fixture_content(pin(2));
            let reservation = runtime.reserve_fresh_session(entered).map_err(debug)?;
            runtime.commit_fresh_session(reservation).map_err(debug)?
        };
        let (placement, _, _) = Box::pin(destination.initialize_first_entry(
            &request,
            entered,
            request.operation().authorization.transport,
            actor,
        ))
        .await;
        assert_eq!(placement, FirstEntryOutcome::Positioned);
        assert_eq!(position(&destination, actor).await?, logout_cell);
        assert_eq!(possessions(h).await?, before, "nothing is lost or doubled");
        assert_eq!(
            live_sessions(h).await?,
            [(entered.as_bytes().to_vec(), there.to_vec())]
        );
        let guard: (Vec<u8>, i64) = sqlx::query_as(
            "SELECT uuid_send(last_channel_id),switch_count FROM game_channel_switch_guards \
             WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .bind(id(42).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(guard, (there.to_vec(), 1));

        // The Character now saves under Channel 44's generation; its Channel 43 fence is dead.
        let fence = current_fence(&destination, entered).await?;
        assert_eq!(fence.runtime_scope, scope(RECIPIENT_CHANNEL)?);
        assert_eq!(fence.scope_ownership_generation, generation(2)?);
        let saved = stored(&destination, fence).await?;
        refuse_write(&destination, source_fence, fence, saved).await?;
        let record = next_write(saved).1;
        assert_eq!(
            h.root
                .write_character_last_position(&authority, &h.node, fence, 1, record)
                .await
                .map_err(debug)?,
            LastPositionWrite::Written
        );
        assert_eq!(stored(&destination, fence).await?.record, record);
        Ok(())
    })
}

async fn end_session(h: &Harness, session: u8) -> TestResult {
    let ended = sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=3,current_transport_ref=NULL WHERE game_session_id=encode($1,'hex')::uuid AND session_state<>3")
        .bind(id(session).as_slice()).execute(&h.pool).await?;
    assert_eq!(ended.rows_affected(), 1);
    Ok(())
}

#[test]
fn a_world_reset_waits_for_both_channels_of_one_node_postgres() -> TestResult {
    routed("one_node_world_reset", async |h| {
        let world = world_id()?;
        let (_controller, content) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                world,
                Some(include_bytes!(
                    "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
                )),
            );
        let room = content.qualified_room();
        prepare_current_session(h).await?;
        let _second = world_fixture::admit_second_channel(h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let (server, client, frame) = (
            room.compiled().server_digest(),
            room.compiled().client_digest(),
            room.frame_binding().digest(),
        );
        for channel in [43, RECIPIENT_CHANNEL] {
            record_activation(h, channel_id(channel)?, server, client, frame).await?;
        }
        for sql in [
            "SELECT game_world_reset_initialize(encode($1,'hex')::uuid,$2,$3,$2,$4,$5,'TIBIA_SERVER_SAVE_BERLIN_06',1)",
            "SELECT game_world_reset_publish(encode($1,'hex')::uuid,0,$2,$3,$2,$4,$5,'[]'::jsonb,1)",
        ] {
            let done: bool = sqlx::query_scalar(sql)
                .bind(world.as_bytes().as_slice())
                .bind(server.as_slice())
                .bind(room.movement_cells().scope().map_revision.as_str())
                .bind(client.as_slice())
                .bind(frame.as_slice())
                .fetch_one(&h.pool)
                .await?;
            assert!(done, "{sql}");
        }
        let reset = h
            .root
            .retiring_world_reset(world)
            .await?
            .ok_or("retiring reset")?;
        let finish = || async {
            h.root
                .finish_world_reset(&authority, &h.node, &reset, room, room)
                .await
                .map_err(debug)
        };
        let activations = || async {
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_content_activations")
                .fetch_one(&h.pool)
                .await
        };

        assert_eq!(finish().await?, None, "both Channels are live");
        end_session(h, 50).await?;
        world_fixture::replace_owner(h, scope(43)?, &h.node, 85).await?;
        assert_eq!(finish().await?, None, "Channel 44 is not re-assigned");
        world_fixture::replace_owner(h, scope(RECIPIENT_CHANNEL)?, &h.node, 86).await?;
        assert_eq!(finish().await?, None, "Channel 44 still has a session");
        assert_eq!(h.root.active_world_reset_epoch(world).await?, Some(0));
        assert!(h.root.retiring_world_reset(world).await?.is_some());
        assert_eq!(activations().await?, 2);

        end_session(h, RECIPIENT_SESSION).await?;
        assert_eq!(finish().await?, Some(1));
        assert_eq!(
            finish().await?,
            Some(1),
            "a repeated finish activates nothing"
        );
        assert_eq!(h.root.active_world_reset_epoch(world).await?, Some(1));
        assert!(h.root.retiring_world_reset(world).await?.is_none());
        assert_eq!(activations().await?, 4);
        for channel in [43, RECIPIENT_CHANNEL] {
            let issued = h
                .root
                .read_current_content_activation(world, channel_id(channel)?)
                .await?
                .ok_or("content activation")?;
            assert_eq!(issued.activation_sequence, 2);
        }
        Ok(())
    })
}
