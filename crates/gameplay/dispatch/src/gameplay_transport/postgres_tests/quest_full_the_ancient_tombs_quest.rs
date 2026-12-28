//! Fresh Tarpit Tomb slice. Only travel between map crops and a purchased Scarab
//! Coin are prepared. The pass must come from Morguthis's corpse.
use super::fixture::{Harness, debug, id};
use super::l6_world_pickups_fixtures::{ExpectedTeleport, NativeCrop, native_scene};
use super::quest_world_callbacks_fixtures::{local, wire};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::channel_content_pin::ChannelContentPin;

use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::{
    connection::{FirstEntryOutcome, FreshAdmissionAuthority, UseCommand},
    item_move::{LoopMove, LoopMoveResult, LoopTarget},
    item_view::ItemKey,
};
use oteryn_gameplay_quests::quest::{
    carried_step, loader,
    world_callbacks::{self, Callback, Position, ground_add},
};
use oteryn_gameplay_world::map::view::MapFacts;
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
    encode_step_intent,
};
use oteryn_protocol_oteryn::{
    item_view::WorldTilePosition,
    world_object::{UseDisposition, WorldObjectTarget, decode_use_result, encode_use_intent},
};
use std::sync::Arc;

macro_rules! region {
    ($name:literal) => {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/world/placements/region-z",
            $name,
            ".b3"
        ))
    };
}

async fn position_player(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    actor: crate::foundation::ExactActorRef,
    position: Position,
) -> TestResult {
    let map = owner.bundle_map().ok_or("Tarpit map")?;
    let doors = crate::map::floor::BundleDoors(map.facts.doors());
    let mut runtime = owner.runtime.lock().await;
    let previous = runtime.read_actor_position(actor).map_err(debug)?;
    if previous.position() != local(position) {
        let proof = crate::map::floor::prepare_quest_callback_teleport(
            &runtime,
            &owner.movement_cells,
            actor,
            admitted.game_session_id,
            previous,
            local(position),
            false,
            &doors,
        )
        .map_err(debug)?;
        runtime.commit_source_step(proof).map_err(debug)?;
    }
    Ok(())
}

fn target(cb: &Callback) -> TestResult<Position> {
    Ok(cb
        .selector
        .native
        .as_ref()
        .ok_or("native tomb tile")?
        .position)
}

fn crop(p: Position, end: Position) -> TestResult<NativeCrop> {
    let z = p.floor.unsigned_abs();
    let bytes: &'static [u8] = match z {
        8 => region!("08-x129-y127"),
        13 => region!("13-x129-y127"),
        14 => region!("14-x129-y127"),
        15 if p.y / 256 == 127 => region!("15-x129-y127"),
        15 => region!("15-x129-y128"),
        _ => return Err("unexpected tomb region".into()),
    };
    Ok(NativeCrop {
        bytes,
        region: (z, p.x / 256, p.y / 256),
        bounds: (p.x, p.y, end.x + 1, end.y + 1),
        start: (p.x, p.y),
        expected: vec![],
    })
}

async fn step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    from: Position,
    direction: StepDirection,
    to: Position,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("actor")?;
    position_player(owner, admitted, actor, from).await?;
    owner.clock_origin -= std::time::Duration::from_secs(2);
    let ordinal = admitted.continuity.next_command_id;
    let reply = wire(
        owner,
        admitted,
        ordinal,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(direction),
    )
    .await?;
    assert_eq!(
        decode_step_result(&reply).map_err(debug)?,
        StepDisposition::Moved
    );
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(to),
        "from {from:?}"
    );
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    Ok(())
}

async fn use_object(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    callback: &Callback,
) -> TestResult<UseDisposition> {
    owner.clock_origin -= std::time::Duration::from_secs(2);
    let tile = callback.selector.native.as_ref().ok_or("native object")?;
    let p = tile.position;
    let key = oteryn_world_bundle::bundle::placement_key(p.floor, p.x, p.y, tile.ordinal)
        .ok_or("placement")?;
    let map = owner.bundle_map().ok_or("map")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let payload = encode_use_intent(&WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
    .map_err(debug)?;
    let ordinal = admitted.continuity.next_command_id;
    let reply = wire(owner, admitted, ordinal, 2, payload).await?;
    decode_use_result(&reply).map_err(debug)
}

async fn progress(h: &Harness, track: &str) -> TestResult<Option<i64>> {
    Ok(sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2").bind(id(41).as_slice()).bind(track).fetch_optional(&h.pool).await?)
}

async fn carried(h: &Harness, item: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE i.lifecycle=1 AND i.definition_production_key=$1").bind(item).fetch_one(&h.pool).await?)
}

#[test]
fn fresh_tarpit_coin_to_right_horn() -> TestResult {
    if std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL").is_err() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(
        256 << 20,
        async move |admin| {
            let basin = ground_add::rules()
                .map_err(debug)?
                .iter()
                .find(|r| r.key.ends_with("ancient-tombs-9038"))
                .ok_or("Tarpit basin")?;
            let callbacks = world_callbacks::embedded_callbacks()?;
            let find = |suffix: &str| {
                callbacks
                    .iter()
                    .find(|c| c.quest == basin.quest && c.key.ends_with(suffix))
                    .ok_or("tomb callback")
            };
            let entry = find("morguthis-entry")?;
            let gate = find("morguthis-seven-flame-gate")?;
            let chest = find("morguthis-sarcophagus")?;
            let portal = find("ancient-tombs-key-3950")?;
            let pass = carried_step::recipe(&portal.key).ok_or("Sword Hilt pass")?;
            let start = basin.recipient.ok_or("Mystic Flame")?;
            let arrival = basin.destination.ok_or("deep tomb")?;

            let west = |p: Position| Position { x: p.x - 1, ..p };
            let south = |p: Position| Position { y: p.y + 1, ..p };
            let origin = local(south(start));
            let control = find("morguthis-wall-2616")?;
            let wall = control
                .effects
                .scene
                .as_ref()
                .and_then(|s| s.open.first())
                .ok_or("Tarpit wall")?
                .position;
            let before_wall = Position {
                y: wall.y - 1,
                ..wall
            };
            let door = west(target(entry)?);
            let arena = entry.teleport.ok_or("arena")?;
            let approach = south(target(gate)?);
            let boss = gate.teleport.ok_or("boss")?;
            let field = target(portal)?;
            let north = Position {
                y: field.y - 1,
                ..field
            };
            let shadow = find("mahrdis-room")?;
            let pad = target(shadow)?;
            let landing = shadow.teleport.ok_or("Mahrdis landing")?;
            let mut crops = vec![
                crop(south(start), south(start))?,
                crop(start, start)?,
                crop(west(pad), pad)?,
                crop(landing, landing)?,
                crop(target(control)?, south(target(control)?))?,
                crop(before_wall, south(wall))?,
                crop(basin.anchor, basin.anchor)?,
                crop(arrival, arrival)?,
                crop(door, arena)?,
                crop(boss, approach)?,
                crop(north, field)?,
                crop(pass.missing, pass.missing)?,
                crop(target(chest)?, pass.success)?,
            ];
            let mut flames = Vec::new();
            for i in 1..=7 {
                let flame = find(&format!("morguthis-flame-{i}"))?;
                let p = target(flame)?;
                crops.push(crop(west(p), p)?);
                flames.push(flame);
            }
            let h =
                Harness::create_with_admission_seed(admin, "tarpit_journey", false, false).await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut deps = Dependencies::new()?;
            let (controller, activated) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    deps.admitted.world_id,
                    "content-1",
                )?;
            let generation = controller.active().ok_or("content generation")?;
            let native = generation.native_gameplay().ok_or("native content")?;

            let world = native_scene(
                native,
                crops,
                &[ExpectedTeleport {
                    position: (pad.x, pad.y, pad.floor.unsigned_abs()),
                    ordinal: 1,
                    destination: (landing.x, landing.y, landing.floor.unsigned_abs()),
                }],
            )?;
            let cells = world
                .movement_cells(activated.qualified_room().movement_cells())
                .map_err(debug)?;
            let frame = world.frame_binding_digest(deps.admitted.world_id);
            let room = activated
                .qualified_room()
                .bundle_view(
                    cells.clone(),
                    frame,
                    world.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: origin.x,
                        y: origin.y,
                        floor: origin.floor,
                    },
                )
                .ok_or("tomb bundle room")?;
            let pin = ChannelContentPin::from_activation(
                deps.admitted.world_id,
                1,
                generation.identity().server_artifact_digest(),
                generation.identity().client_artifact_digest(),
                frame,
                world.map_revision_digest(),
                (origin.x, origin.y, origin.floor),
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
                pin,
            )
            .map_err(debug)?;
            let reservation = runtime
                .reserve_fresh_session(deps.admitted.game_session_id)
                .map_err(debug)?;
            deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_pinned_test_position(deps.actor, origin)
                .map_err(debug)?;
            deps.runtime = tokio::sync::Mutex::new(runtime);

            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(generation);
            owner.movement_cells = (&cells).into();
            owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
            owner.quest_catalogue = Some(Arc::new(
                loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?
                    .catalogue()
                    .clone(),
            ));
            let mut admitted = deps.admitted;
            admitted.runtime_actor = Some(deps.actor);
            admitted.first_entry = FirstEntryOutcome::Positioned;
            let fence = owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|()| "quest fence")?
                .ok_or("quest fence")?;
            admitted.item_fence = Some(fence.item_fence());
            owner
                .runtime
                .lock()
                .await
                .bind_attacker_lease(
                    deps.actor,
                    admitted.game_session_id,
                    crate::foundation::CharacterLease::new(
                        crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                            .map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(frame.as_slice()).execute(&h.pool).await?;
            let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
            h.root
                .initialize_admission_equipment(
                    &authority,
                    &h.node,
                    &fence.item_fence(),
                    generation.identity().server_artifact_digest(),
                    fresh.operation(),
                )
                .await
                .map_err(debug)?;

            super::item_look_fixtures::seed_main_backpack(&h, &[(&basin.item, 1)]).await?;
            owner.admit_progression_session(&mut admitted).await;
            deps.initialize(&owner).await;
            owner.admit_quest_session(&admitted).await;
            let actor = deps.actor;
            let initial = basin.progress.first().ok_or("quest start")?;
            assert_eq!(progress(&h, &initial.track).await?, None);
            step(
                &mut owner,
                &mut admitted,
                south(start),
                StepDirection::North,
                start,
            )
            .await?;
            let payment = LoopMove {
                item: ItemKey::Instance(id(71)),
                count: None,
                slot: None,
                target: LoopTarget::Ground(WorldTilePosition {
                    x: basin.anchor.x.into(),
                    y: basin.anchor.y.into(),
                    floor: basin.anchor.floor.into(),
                }),
            };
            let command = UseCommand {
                command_id: 10000,
                game_session_id: admitted.game_session_id,
                item_fence: admitted.item_fence,
            };
            assert_eq!(
                owner.move_loop_item(actor, command, payment).await,
                LoopMoveResult::Committed
            );
            assert_eq!(carried(&h, &basin.item).await?, 0);
            assert_eq!(progress(&h, &initial.track).await?, Some(initial.value));
            assert_eq!(
                owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position(),
                local(arrival)
            );
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
            position_player(&owner, &admitted, actor, south(target(control)?)).await?;
            assert_eq!(
                use_object(&mut owner, &mut admitted, control).await?,
                UseDisposition::Committed
            );
            step(
                &mut owner,
                &mut admitted,
                before_wall,
                StepDirection::South,
                wall,
            )
            .await?;
            step(&mut owner, &mut admitted, door, StepDirection::East, arena).await?;
            let treasure = &entry.storage.last().ok_or("treasure")?.track;
            assert_eq!(progress(&h, treasure).await?, Some(1));
            for (i, flame) in flames.iter().enumerate() {
                if i == 6 {
                    step(
                        &mut owner,
                        &mut admitted,
                        approach,
                        StepDirection::North,
                        approach,
                    )
                    .await?;
                    assert_eq!(progress(&h, treasure).await?, Some(1));
                }
                let p = target(flame)?;
                step(&mut owner, &mut admitted, west(p), StepDirection::East, p).await?;
                assert_eq!(
                    progress(&h, &flame.storage.first().ok_or("flame flag")?.track).await?,
                    Some(1)
                );
            }
            step(
                &mut owner,
                &mut admitted,
                approach,
                StepDirection::North,
                boss,
            )
            .await?;
            assert_eq!(progress(&h, treasure).await?, Some(2));
            assert_eq!(carried(&h, pass.item).await?, 0);
            super::l6_tomb_native_fixtures::hunt_pass(&owner, &admitted, &h, pass).await?;
            assert_eq!(carried(&h, pass.item).await?, i64::from(pass.count));
            step(
                &mut owner,
                &mut admitted,
                north,
                StepDirection::South,
                pass.success,
            )
            .await?;
            assert_eq!(carried(&h, pass.item).await?, 0);
            let p = target(chest)?;
            step(
                &mut owner,
                &mut admitted,
                pass.success,
                StepDirection::North,
                south(p),
            )
            .await?;
            let reward = chest.item_reward().as_ref().ok_or("Right Horn")?;
            assert_eq!(reward.item, "oteryn:item.tibia.i3224");
            assert_eq!(carried(&h, &reward.item).await?, 0);
            for expected in [UseDisposition::Committed, UseDisposition::Rejected] {
                assert_eq!(
                    use_object(&mut owner, &mut admitted, chest).await?,
                    expected
                );
                assert_eq!(carried(&h, &reward.item).await?, i64::from(reward.count));
                assert_eq!(
                    progress(&h, &chest.storage.first().ok_or("claim")?.track).await?,
                    Some(1)
                );
            }
            // A Tarpit sacrifice cannot unlock Shadow Tomb through the raw B3 teleport.
            let shadow_track = &shadow.storage.first().ok_or("Shadow Tomb progress")?.track;
            assert_eq!(progress(&h, shadow_track).await?, None);
            step(
                &mut owner,
                &mut admitted,
                west(pad),
                StepDirection::East,
                west(pad),
            )
            .await?;
            assert_eq!(progress(&h, shadow_track).await?, None);
            Ok(())
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED fresh_tarpit_coin_to_right_horn duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}
