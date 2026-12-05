use super::fixture::{Harness, debug, id};
use super::loop_monster_fixtures::fixture::{cell, next_pass, run_case};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::native_gameplay::{PinnedGameplayBytes, test_support::try_activate_input};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use sha2::{Digest, Sha256};

const CRATE: &str = "oteryn:item.tibia.i2454";
const RAT: &str = "oteryn:creature.rat";
const RABBIT: &str = "oteryn:creature.rabbit";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    MoveItem,
    DestroyItem,
    MoveCreature,
    NoFlags,
}

#[test]
fn monster_with_push_items_moves_movable_items_off_its_path() -> TestResult {
    run_case(async |harness| scenario(harness, Case::MoveItem).await)
}

#[test]
fn monster_with_push_items_destroys_items_when_no_free_tile() -> TestResult {
    run_case(async |harness| scenario(harness, Case::DestroyItem).await)
}

#[test]
fn monster_with_push_creatures_pushes_weaker_monster() -> TestResult {
    run_case(async |harness| scenario(harness, Case::MoveCreature).await)
}

#[test]
fn monster_without_push_flags_is_blocked() -> TestResult {
    run_case(async |harness| scenario(harness, Case::NoFlags).await)
}

fn pinned(bytes: Vec<u8>) -> PinnedGameplayBytes {
    PinnedGameplayBytes {
        sha256: Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
        bytes,
    }
}

async fn scenario(harness: &Harness, case: Case) -> TestResult {
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let source = include_bytes!(
        "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
    );
    let mut input = super::death_ml_loss_composed_fixtures::production_input_with_source(
        "content-1",
        Some(source),
    )?;
    // The pinned Thalom map has a movable blocking crate at (8,1,-6).
    // For a southward step, the west candidate is an authored wall and
    // the east candidate is clear unless the fixture player stands there.
    let (start, blocked) = if case == Case::MoveCreature {
        (cell(2), cell(3))
    } else {
        (
            MovementLocalPosition {
                x: 8,
                y: 0,
                floor: -6,
            },
            MovementLocalPosition {
                x: 8,
                y: 1,
                floor: -6,
            },
        )
    };
    let landing = MovementLocalPosition {
        x: blocked.x + 1,
        ..blocked
    };
    // The dispatch census admits a monster only when a player can see it.
    let entry = match case {
        Case::MoveCreature => (2, 11, -7),
        Case::DestroyItem => (landing.x, landing.y, landing.floor),
        Case::MoveItem | Case::NoFlags => (landing.x, start.y, start.floor),
    };
    let mut profiles: serde_json::Value = serde_json::from_slice(&input.creature_profiles.bytes)?;
    let records = profiles["records"]
        .as_array_mut()
        .ok_or("creature records")?;
    for record in records {
        let is_rat = record["profile"]["target"]["key"] == RAT;
        let is_rabbit = record["profile"]["target"]["key"] == RABBIT;
        if !is_rat && !is_rabbit {
            continue;
        }
        let behavior = &mut record["behavior"];
        let movement = &mut behavior["data"]["profile"]["movement"];
        if is_rat {
            movement["push_items"] = matches!(case, Case::MoveItem | Case::DestroyItem).into();
            movement["push_creatures"] = (case == Case::MoveCreature).into();
        } else {
            // Keep the rabbit's base speed and pushability. Its own Think
            // shouldn't move it before the rat's deadline fires.
            movement["can_walk"] = false.into();
        }
        let behavior = behavior.clone();
        if let Some(roots) = record["attack_definitions"]["profiles"].as_array_mut() {
            for root in roots {
                if root["target"] == behavior["target"] {
                    *root = behavior.clone();
                }
            }
        }
    }
    input.creature_profiles = pinned(serde_json::to_vec(&profiles)?);
    let (controller, pin) = try_activate_input(deps.admitted.world_id, &input).map_err(debug)?;
    let active = controller.active().ok_or("active")?;
    deps.room = pin.qualified_room().clone();
    deps.combat_room = Some(deps.room.clone());
    let channel_pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        pin.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        deps.room.map_revision_digest(),
        entry,
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        8,
        channel_pin,
    )
    .map_err(debug)?;
    active
        .native_gameplay()
        .ok_or("native")?
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let spawn_point = |position: MovementLocalPosition, key: &str| -> TestResult<_> {
        let health = u64::try_from(runtime.companion_policy(key).map_err(debug)?.maximum_health)?;
        Ok((
            (position.x, position.y, position.floor),
            60_000,
            key.to_owned(),
            health,
            false,
        ))
    };
    let mut points = vec![spawn_point(blocked, RAT)?];
    if case == Case::MoveCreature {
        points.push(spawn_point(landing, RABBIT)?);
    }
    runtime
        .begin_activation_spawn_sources(vec![(points, 1_000)])
        .map_err(debug)?;
    runtime.realize_activation_spawn_window(0).map_err(debug)?;
    let census = runtime.spawn_point_creatures();
    let rat = census[0].2.ok_or("rat actor")?;
    let rabbit = census.get(1).and_then(|point| point.2);
    let before = runtime.read_actor_position(rat).map_err(debug)?;
    runtime
        .borrow_movement_position()
        .commit_creature_relocation(rat, before, start)
        .map_err(debug)?;
    if let Some(rabbit) = rabbit {
        let before = runtime.read_actor_position(rabbit).map_err(debug)?;
        runtime
            .borrow_movement_position()
            .commit_creature_relocation(rabbit, before, blocked)
            .map_err(debug)?;
    }
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let mut owner = deps.owner(harness, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = deps.room.movement_cells().into();
    owner.clock_origin -= std::time::Duration::from_secs(10);

    let item = if case != Case::MoveCreature {
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        let permit = owner
            .spell_lane_permit()
            .await
            .ok_or("map initialization lane")?;
        let runtime = deps.runtime.lock().await;
        let proof =
            crate::spell::source_map_initialization::CurrentNativeMapInitialization::from_current_owner(
                &runtime, &deps.room, active.native_gameplay().ok_or("native")?,
            ).map_err(debug)?;
        harness
            .root
            .initialize_native_map_current_owner(&permit, &authority, &harness.node, &proof)
            .await
            .map_err(debug)?;
        Some(
            sqlx::query_scalar::<_, String>(
                "SELECT item_instance_id::text FROM game_native_map_item_receipts
             WHERE spatial_position=$1 AND definition_key=$2",
            )
            .bind(address(blocked))
            .bind(CRATE)
            .fetch_one(&harness.pool)
            .await?,
        )
    } else {
        None
    };
    crate::gameplay_transport::monster_profile_cycle::with_native_ai_seed([1; 32], async {
        owner.drain_monster_melee().await;
        assert!(
            owner
                .states
                .spell_states
                .lock()
                .await
                .monster_melee
                .creature_ai
                .state(rat)
                .is_some(),
            "dispatch must admit the rat into native AI before checking its movement",
        );
        next_pass(&mut owner).await
    })
    .await?;
    let runtime = deps.runtime.lock().await;
    let after = runtime.read_actor_position(rat).map_err(debug)?.position();
    if let Some(rabbit) = rabbit {
        let pushed = runtime
            .read_actor_position(rabbit)
            .map_err(debug)?
            .position();
        assert_eq!(
            pushed.x.abs_diff(blocked.x) + pushed.y.abs_diff(blocked.y),
            1,
            "creature must be pushed one tile"
        );
        assert_eq!(pushed.floor, blocked.floor);
    }
    drop(runtime);
    if let Some(item) = item {
        let row: (i16, Option<Vec<u8>>, String) = sqlx::query_as(
            "SELECT i.lifecycle,g.spatial_position,i.state_revision::text
               FROM game_item_instances i LEFT JOIN game_item_ground_locations g USING(item_instance_id)
              WHERE i.item_instance_id=$1::uuid",
        ).bind(item).fetch_one(&harness.pool).await?;
        match case {
            Case::MoveItem => {
                assert_eq!(row.0, 1);
                let position = row.1.ok_or("relocated ground row")?;
                assert_eq!(position, address(landing), "durable blocker must move east");
                assert_eq!(row.2, "2");
            }
            Case::DestroyItem => assert_eq!(
                row,
                (2, None, "2".into()),
                "unmovable blocker must be retired"
            ),
            Case::NoFlags => assert_eq!(row, (1, Some(address(blocked)), "1".into())),
            Case::MoveCreature => unreachable!(),
        }
    }
    if case == Case::NoFlags {
        assert_eq!(after, start);
    } else {
        assert_eq!(after, blocked, "monster must step onto the cleared tile");
    }
    Ok(())
}

fn address(at: MovementLocalPosition) -> Vec<u8> {
    [
        at.x.to_be_bytes().as_slice(),
        at.y.to_be_bytes().as_slice(),
        at.floor.to_be_bytes().as_slice(),
    ]
    .concat()
}
