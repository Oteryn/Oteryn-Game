#[path = "f_m06_cases/f_m06_wire_recording.rs"]
mod f_m06_wire_recording;
use super::fixture::{Harness, debug, id, run};
use super::item_craft_fixtures::exchange;
use super::{Dependencies, TestResult, prepare_current_session};

use oteryn_gameplay_world::map::view::MapFacts;

use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};

use crate::gameplay_transport::capabilities::SelectedCapabilities;

use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::item_view::ItemKey;

use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};

#[test]
fn keyed_use_refuses_missing_door_and_wrong_map_pin_without_moving() -> TestResult {
    door_case(
        DoorCase::Target,
        "keyed_use_refuses_missing_door_and_wrong_map_pin_without_moving",
    )
}

#[test]
fn fresh_keyed_use_during_cooldown_preserves_the_open_door() -> TestResult {
    door_case(
        DoorCase::Cooldown,
        "fresh_keyed_use_during_cooldown_preserves_the_open_door",
    )
}

#[test]
fn keyed_use_beyond_reach_preserves_actor_and_door() -> TestResult {
    door_case(
        DoorCase::Reach,
        "keyed_use_beyond_reach_preserves_actor_and_door",
    )
}

#[test]
fn key_owned_by_another_character_cannot_open_the_door() -> TestResult {
    door_case(
        DoorCase::Foreign,
        "key_owned_by_another_character_cannot_open_the_door",
    )
}

#[test]
fn retired_key_cannot_open_the_door_from_its_previous_instance() -> TestResult {
    door_case(
        DoorCase::Retired,
        "retired_key_cannot_open_the_door_from_its_previous_instance",
    )
}

#[test]
fn unavailable_quest_storage_keeps_the_door_closed_until_reloaded() -> TestResult {
    door_case(
        DoorCase::StorageUnavailable,
        "unavailable_quest_storage_keeps_the_door_closed_until_reloaded",
    )
}

#[test]
fn quest_door_step_out_prefers_east_then_south_for_the_doorway_item() -> TestResult {
    door_case(DoorCase::DisplaceEast, "quest_door_step_out_prefers_east")?;
    door_case(
        DoorCase::DisplaceSouth,
        "quest_door_step_out_falls_back_to_south",
    )
}

#[test]
fn quest_door_step_out_with_no_item_destination_leaves_pose_and_custody_unchanged() -> TestResult {
    door_case(
        DoorCase::DisplaceBlocked,
        "quest_door_step_out_with_no_item_destination_leaves_pose_and_custody_unchanged",
    )
}

#[test]
fn direct_use_of_key_opened_door_closes_to_unlocked_appearance() -> TestResult {
    door_case(
        DoorCase::KeyOpenPose,
        "direct_use_of_key_opened_door_closes_to_unlocked_appearance",
    )
}

#[test]
fn carried_key_from_memory_waits_for_no_connection() -> TestResult {
    door_case(
        DoorCase::Memory,
        "carried_key_from_memory_waits_for_no_connection",
    )
}

#[test]
fn replacement_generation_owns_both_keyed_door_transitions() -> TestResult {
    door_case(
        DoorCase::StaleKey,
        "replacement_generation_owns_both_keyed_door_transitions",
    )
}

#[test]
fn resume_after_lost_step_reply_relocates_doorway_item_and_closes_once() -> TestResult {
    door_case(
        DoorCase::ResumeClose,
        "resume_after_lost_step_reply_relocates_doorway_item_and_closes_once",
    )
}

#[test]
fn level_eight_door_transforms_at_its_action_number_boundary() -> TestResult {
    door_case(
        DoorCase::LevelAppearance,
        "level_eight_door_transforms_at_its_action_number_boundary",
    )
}

#[test]
fn native_key_use_reports_wrong_key_and_projects_the_open_pose() -> TestResult {
    door_case(
        DoorCase::ClientKey,
        "native_key_use_reports_wrong_key_and_projects_the_open_pose",
    )
}

#[test]
fn native_quest_use_reports_locked_then_tracks_entry_and_automatic_close() -> TestResult {
    door_case(
        DoorCase::ClientQuest,
        "native_quest_use_reports_locked_then_tracks_entry_and_automatic_close",
    )
}

#[derive(Clone, Copy)]
enum DoorCase {
    Target,
    Cooldown,
    Reach,
    Foreign,
    Retired,
    StorageUnavailable,
    DisplaceEast,
    DisplaceSouth,
    DisplaceBlocked,
    KeyOpenPose,
    StaleKey,
    Memory,
    ResumeClose,
    LevelAppearance,
    ClientKey,
    ClientQuest,
}

fn door_case(case: DoorCase, name: &'static str) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async |admin| scenario(admin, case, name).await)
    })
}

async fn scenario(admin: String, case: DoorCase, name: &str) -> TestResult {
    let (door_x, door_y, door_floor) = (6_u16, 0_u16, -7_i8);
    let with_coin = matches!(
        case,
        DoorCase::DisplaceEast
            | DoorCase::DisplaceSouth
            | DoorCase::DisplaceBlocked
            | DoorCase::ResumeClose
    );
    let quest_door =
        with_coin || matches!(case, DoorCase::StorageUnavailable | DoorCase::ClientQuest);
    let level_door = matches!(case, DoorCase::LevelAppearance);
    // Crystal 201189f8 data/libs/tables/doors.lua:4,9,203.
    let (door, door_action) = if quest_door {
        ("oteryn:item.tibia.i5113", 10089)
    } else if level_door {
        // Crystal 201189f8 data/libs/tables/doors.lua:274 and
        // data/scripts/actions/doors/level_door.lua:15-19.
        ("oteryn:item.tibia.i5111", 1008)
    } else {
        ("oteryn:item.tibia.i1628", 4321)
    };
    let harness = Harness::create_with_admission_seed(admin, "f_m06_key", true, false).await?;
    super::reset();
    let recovery_source = if matches!(case, DoorCase::ResumeClose) {
        let source = super::house_transfer_fixtures::RecoverySource::start(&harness).await?;
        super::house_transfer_fixtures::prepare_owned_session(&harness).await?;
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

    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(
            deps.admitted.world_id,
            None,
        );
    let active = controller.active().ok_or("active")?;
    let native = active.native_gameplay().ok_or("native")?;
    let index = native.item_index().ok_or("index")?;
    let station_pos = crate::map::overlay::TilePos {
        x: door_x,
        y: door_y,
        floor: door_floor,
    };
    let placement_key = crate::map::view::placement_key(station_pos, 1).ok_or("door placement")?;
    let key_item = "oteryn:item.tibia.i2967";
    let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
    let (bytes, mut pins) = crate::map::boot::tests::bundle_with_item_ids(
        (door, reference(door).ok_or("door")?.get() - 1),
        (
            "oteryn:item.tibia.i3031",
            reference("oteryn:item.tibia.i3031").ok_or("coin")?.get() - 1,
        ),
    );
    let mut data = oteryn_world_bundle::bundle::read(&bytes)?;

    let tiles = &mut data.sectors.first_mut().ok_or("door sector")?.tiles;
    let coin = tiles
        .iter()
        .find(|tile| tile.x == 7)
        .and_then(|tile| tile.items.last())
        .ok_or("coin")?
        .clone();
    let doorway = tiles
        .iter_mut()
        .find(|tile| tile.x == door_x)
        .ok_or("door tile")?;
    doorway.items.get_mut(1).ok_or("door entry")?.attrs.action = Some(door_action);
    if with_coin {
        doorway.items.push(coin);
        let west = tiles
            .iter_mut()
            .find(|tile| tile.x == 5)
            .ok_or("west exit")?;
        west.items.truncate(1);
        if !matches!(case, DoorCase::DisplaceBlocked) {
            let mut south = west.clone();
            south.x = door_x;
            south.y = 1;
            tiles.push(south);
        }
    }
    let bytes = oteryn_world_bundle_compiler::bundle::write_with_npcs(
        &data.manifest,
        &data.sectors,
        &data.spawns,
        &data.npcs,
    )?;
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let map = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: crate::map::overlay::TilePos {
                    x: door_x + 1,
                    y: door_y,
                    floor: door_floor,
                },
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| {
                use crate::content::{ReferenceItemField, ReferenceItemType};
                let policy = native.item_policy(key, "definition-r1")?.record();
                Some(crate::map::facts::ItemDefinition {
                    reference: reference(key)?,
                    solid: policy.attributes.blocks_movement,
                    blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                    pickupable: matches!(&policy.semantics.physical, ReferenceItemField::Known(p) if p.pickupable == ReferenceItemField::Known(true)),
                    door: matches!(&policy.semantics.classification, ReferenceItemField::Known(c) if c.item_type == ReferenceItemField::Known(ReferenceItemType::Door)),
                })
            },
        )
        .map_err(debug)?;
    let cells = map
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = map.frame_binding_digest(deps.admitted.world_id);
    if quest_door || level_door || matches!(case, DoorCase::ClientKey | DoorCase::Memory) {
        deps.room = pin.qualified_room().clone();
        deps.combat_room = Some(
            deps.room
                .bundle_view(
                    cells.clone(),
                    frame,
                    map.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: 7,
                        y: 0,
                        floor: 7,
                    },
                )
                .ok_or("bundle combat view")?,
        );
    }
    let content_pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        (
            i32::from(door_x + 1),
            i32::from(door_y),
            -i16::from(door_floor),
        ),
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
        .initialize_pinned_test_position(
            deps.actor,
            MovementLocalPosition {
                x: if matches!(case, DoorCase::Reach) {
                    3
                } else {
                    i32::from(door_x + 1)
                },
                y: i32::from(door_y),
                floor: -i16::from(door_floor),
            },
        )
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let mut owner = deps.owner(&harness, &authority);
    owner.active_generation = Some(active);
    if let Some(source) = &recovery_source {
        owner.evidence = &source.evidence;
    }
    owner.movement_cells = (&cells).into();
    deps.initialize(&owner).await;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?
            .0;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;

    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(frame.as_slice()).execute(&harness.pool).await?;
    if quest_door || level_door || matches!(case, DoorCase::ClientKey | DoorCase::Memory) {
        use crate::foundation::{CharacterId, CharacterLease};
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                fence.game_session_id,
                CharacterLease::new(
                    CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        if quest_door && !matches!(case, DoorCase::ClientQuest) {
            seed_quest_storage(&harness).await?;
        }
    }
    if !quest_door && !level_door {
        let entries = [(key_item, 1), ("oteryn:item.tibia.i2968", 1)];
        let count = if matches!(case, DoorCase::ClientKey) {
            2
        } else {
            1
        };
        super::item_look_fixtures::seed_main_backpack(&harness, &entries[..count]).await?;
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let inserted = sqlx::query("INSERT INTO game_item_keys(item_instance_id,key_number,minted_transaction_id) SELECT item_instance_id,4321,game_character_uuid_v7() FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                    .bind(id(71).as_slice()).execute(&mut *tx).await?;
        assert_eq!(inserted.rows_affected(), 1);
        if matches!(case, DoorCase::ClientKey) {
            let wrong = sqlx::query("INSERT INTO game_item_keys(item_instance_id,key_number,minted_transaction_id) SELECT item_instance_id,4322,game_character_uuid_v7() FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(72).as_slice()).execute(&mut *tx).await?;
            assert_eq!(wrong.rows_affected(), 1);
        }
        tx.commit().await?;
    }
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
            .ok_or("craft offer selectable")?;
    let mut placement = map.base().digest().to_vec();
    placement.extend_from_slice(&placement_key.to_be_bytes());
    let station = WorldObjectTarget {
        placement,
        expected_revision: 0,
    };

    let intent = |station: WorldObjectTarget| UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(station)),
        use_with_position: None,
    };

    let appearance = || {
        map.facts()
            .base_entry(
                station_pos,
                1,
                reference(door).ok_or("door definition")?.get() - 1,
            )
            .map(|entry| entry.appearance_id)
            .ok_or("door appearance")
    };
    let before = owner
        .runtime
        .lock()
        .await
        .read_actor_position(deps.actor)
        .map_err(debug)?;
    let key_ref = Some(reference(key_item).ok_or("carried key definition")?);
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: 1,
        item_fence: Some(fence),
    };
    let instance = ItemKey::Instance(id(71));
    match case {
        DoorCase::KeyOpenPose => {
            // Crystal 201189f8 data/scripts/actions/doors/key_door.lua:44-51,55-73.
            assert_eq!(appearance()?, 1628);
            let payload = encode_item_use_intent(&intent(station.clone())).map_err(debug)?;
            let (next, result, _) = exchange(&owner, admitted, 1, &payload, key_ref).await?;
            assert_eq!(result, UseDisposition::Committed);
            assert_eq!(appearance()?, 1630);
            assert!(map.enterable(station_pos));

            let payload =
                oteryn_protocol_oteryn::world_object::encode_use_intent(&WorldObjectTarget {
                    expected_revision: 1,
                    ..station
                })
                .map_err(debug)?;
            let (_, result, _) = exchange(&owner, next, 2, &payload, None).await?;
            assert_eq!(result, UseDisposition::Committed);
            assert_eq!(appearance()?, 1629);
            assert!(!map.enterable(station_pos));
            assert_eq!(map.facts().doors().revision(placement_key), 2);
        }
        DoorCase::Memory => {
            key_from_memory(&owner, deps.actor, command, &intent(station), || {
                map.facts().doors().revision(placement_key)
            })
            .await?;
        }
        DoorCase::StaleKey => {
            let replaced = fence.connection_generation.get();
            super::set_receipt_replay_generation(&harness.pool, fence, replaced + 1).await?;
            let winner = crate::gameplay_transport::item_fence_of(
                crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                    harness.root.clone(),
                )
                .current_session_at(admitted.game_session_id)
                .await?
                .0,
            )
            .ok_or("replacement fence")?;
            assert_eq!(winner.connection_generation.get(), replaced + 1);
            for revision in 0..2 {
                let target = WorldObjectTarget {
                    expected_revision: revision,
                    ..station.clone()
                };
                assert!(
                    owner
                        .use_bundle_key(deps.actor, command, instance, &target)
                        .await
                        .is_none()
                );
                assert_eq!(map.facts().doors().revision(placement_key), revision);
                assert_eq!(map.enterable(station_pos), revision == 1);

                let current = UseCommand {
                    item_fence: Some(winner),
                    command_id: revision + 1,
                    ..command
                };
                let result = owner
                    .use_bundle_key(deps.actor, current, instance, &target)
                    .await
                    .ok_or("valid successor key authority")?;
                assert_eq!(result.disposition, UseDisposition::Committed);
                assert_eq!(map.facts().doors().revision(placement_key), revision + 1);
                assert_eq!(map.enterable(station_pos), revision == 0);
                owner.clock_origin -= crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN;
            }
        }
        DoorCase::ClientKey | DoorCase::ClientQuest => {
            native_client_door(
                &owner,
                &harness,
                admitted,
                station,
                quest_door,
                key_ref,
                reference("oteryn:item.tibia.i2968"),
            )
            .await?;
        }
        DoorCase::Cooldown => {
            let payload = encode_item_use_intent(&intent(station.clone())).map_err(debug)?;
            let (next, result, _) = exchange(&owner, admitted, 1, &payload, key_ref).await?;
            assert_eq!(result, UseDisposition::Committed);
            assert_eq!(map.facts().doors().revision(placement_key), 1);
            let payload = encode_item_use_intent(&intent(WorldObjectTarget {
                expected_revision: 1,
                ..station
            }))
            .map_err(debug)?;
            // Preserve the first admission timestamp while driving the second call
            // at owner time zero. PostgreSQL latency cannot elapse the cooldown.
            owner.clock_origin = std::time::Instant::now() + std::time::Duration::from_secs(30);
            let (_, result, _) = exchange(&owner, next, 2, &payload, key_ref).await?;
            assert_eq!(result, UseDisposition::Exhausted);
            assert!(map.enterable(station_pos));
            assert_eq!(map.facts().doors().revision(placement_key), 1);
        }
        DoorCase::Target => {
            let mut absent = station.clone();
            let missing =
                crate::map::view::placement_key(station_pos, 9).ok_or("missing entry key")?;
            absent.placement[32..].copy_from_slice(&missing.to_be_bytes());
            let mut wrong_map = station;
            wrong_map.placement[0] ^= 1;
            for (target, expected) in [
                (absent, UseDisposition::NothingToUse),
                (wrong_map, UseDisposition::StaleState),
            ] {
                let payload = encode_item_use_intent(&intent(target)).map_err(debug)?;
                let command = admitted.continuity.next_command_id;
                let (next, result, _) =
                    exchange(&owner, admitted, command, &payload, key_ref).await?;
                admitted = next;
                assert_eq!(result, expected);
                assert!(!map.enterable(station_pos));
                assert_eq!(map.facts().doors().revision(placement_key), 0);
                assert_eq!(
                    owner
                        .runtime
                        .lock()
                        .await
                        .read_actor_position(deps.actor)
                        .map_err(debug)?,
                    before
                );
            }
        }
        DoorCase::Reach => {
            let result = owner
                .use_bundle_key(deps.actor, command, instance, &station)
                .await
                .ok_or("key use owner did not recognize the carried key")?;
            assert_eq!(result.disposition, UseDisposition::TooFar);
            assert!(!map.enterable(station_pos));
            assert_eq!(map.facts().doors().revision(placement_key), 0);
        }
        DoorCase::Foreign | DoorCase::Retired => {
            let inventory = harness
                .root
                .read_item_use_inventory(&authority, &harness.node, fence)
                .await
                .map_err(debug)?;
            assert_eq!(inventory.key_action(id(71)), Some(4321));

            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            if matches!(case, DoorCase::Foreign) {
                sqlx::query("INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,name,sex) SELECT encode($1,'hex')::uuid,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,'Other Key Owner',sex FROM game_character_roots WHERE character_id=encode($2,'hex')::uuid")
                    .bind(id(101).as_slice()).bind(id(41).as_slice()).execute(&mut *tx).await?;
                sqlx::query("UPDATE game_item_container_slots SET character_id=encode($1,'hex')::uuid WHERE item_instance_id=encode($2,'hex')::uuid")
                    .bind(id(101).as_slice()).bind(id(70).as_slice()).execute(&mut *tx).await?;
                let moved = sqlx::query("UPDATE game_item_container_entries SET character_id=encode($1,'hex')::uuid WHERE item_instance_id=encode($2,'hex')::uuid")
                    .bind(id(101).as_slice()).bind(id(71).as_slice()).execute(&mut *tx).await?;
                assert_eq!(moved.rows_affected(), 1);
            } else {
                let removed = sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid")
                    .bind(id(71).as_slice()).execute(&mut *tx).await?;
                assert_eq!(removed.rows_affected(), 1);
                sqlx::query("UPDATE game_item_instances SET lifecycle=2, quantity=0, last_transaction_id=game_character_uuid_v7() WHERE item_instance_id=encode($1,'hex')::uuid")
                    .bind(id(71).as_slice()).execute(&mut *tx).await?;
            }
            tx.commit().await?;
            // Invoke the real USE owner with the exact instance resolved before custody changed.
            assert!(
                owner
                    .use_bundle_key(deps.actor, command, instance, &station)
                    .await
                    .is_none()
            );
            assert!(!map.enterable(station_pos));
            assert_eq!(map.facts().doors().revision(placement_key), 0);
        }
        DoorCase::LevelAppearance => {
            assert_eq!(appearance()?, 5111);
            assert!(!map.enterable(station_pos));
            let payload =
                oteryn_protocol_oteryn::world_object::encode_use_intent(&station).map_err(debug)?;
            let (_, result, _) = exchange(&owner, admitted, 1, &payload, None).await?;
            assert_eq!(
                result,
                UseDisposition::Committed,
                "the cast facts fixture admits level 8"
            );
            assert_eq!(appearance()?, 5112);
            assert_eq!(map.facts().doors().revision(placement_key), 1);
            assert!(map.enterable(station_pos));
            assert_eq!(
                owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(deps.actor)
                    .map_err(debug)?
                    .position(),
                MovementLocalPosition {
                    x: 6,
                    y: 0,
                    floor: 7
                }
            );
        }
        DoorCase::StorageUnavailable
        | DoorCase::DisplaceEast
        | DoorCase::DisplaceSouth
        | DoorCase::DisplaceBlocked
        | DoorCase::ResumeClose => {
            use oteryn_protocol_oteryn::world_object::encode_use_intent;
            use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};

            let payload = encode_use_intent(&station).map_err(debug)?;
            if matches!(case, DoorCase::StorageUnavailable) {
                sqlx::query(
                    "ALTER TABLE game_character_quest_tracks RENAME TO test_hidden_quest_tracks",
                )
                .execute(&harness.pool)
                .await?;
                owner.admit_quest_session(&admitted).await;
                sqlx::query(
                    "ALTER TABLE test_hidden_quest_tracks RENAME TO game_character_quest_tracks",
                )
                .execute(&harness.pool)
                .await?;
                let (next, result, _) = exchange(&owner, admitted, 1, &payload, None).await?;
                assert_eq!(result, UseDisposition::Locked);
                assert_eq!(map.facts().doors().revision(placement_key), 0);
                assert!(!map.enterable(station_pos));
                assert_eq!(
                    owner
                        .runtime
                        .lock()
                        .await
                        .read_actor_position(deps.actor)
                        .map_err(debug)?,
                    before
                );
                admitted = next;
                owner.clock_origin -= crate::gameplay_transport::map_door::WORLD_ACTION_COOLDOWN;
            }

            owner.admit_quest_session(&admitted).await;
            let command = admitted.continuity.next_command_id;
            let (next, result, _) = exchange(&owner, admitted, command, &payload, None).await?;
            assert_eq!(result, UseDisposition::Committed);
            assert!(map.enterable(station_pos));
            assert_eq!(map.facts().doors().revision(placement_key), 1);
            assert_eq!(appearance()?, 5114);
            assert_eq!(
                owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(deps.actor)
                    .map_err(debug)?
                    .position()
                    .x,
                6
            );

            if with_coin {
                let coin_key =
                    crate::map::view::placement_key(station_pos, 2).ok_or("doorway coin")?;
                assert!(!map.facts().base_hidden(coin_key));
                // Crystal 201189f8 data/scripts/movements/closing_door.lua:84-102.
                // With both tiles free, east wins. The probe ignores the departing player, so
                // only another creature on the east tile makes south next.
                let direction = StepDirection::West;
                if matches!(case, DoorCase::DisplaceSouth | DoorCase::DisplaceBlocked) {
                    let session =
                        crate::foundation::GameSessionId::decode(&id(73)).map_err(debug)?;
                    let mut runtime = owner.runtime.lock().await;
                    let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
                    let peer = runtime.commit_fresh_session(reserved).map_err(debug)?;
                    runtime
                        .initialize_pinned_test_position(
                            peer,
                            MovementLocalPosition {
                                x: i32::from(door_x + 1),
                                y: i32::from(door_y),
                                floor: -i16::from(door_floor),
                            },
                        )
                        .map_err(debug)?;
                    owner
                        .states
                        .spell_states
                        .lock()
                        .await
                        .initialize(
                            &runtime,
                            peer,
                            session,
                            crate::gameplay_transport::actor_spell::tests::FACTS,
                            (0, 0),
                            owner.owner_now(),
                        )
                        .ok_or("east neighbour state")?;
                }
                if matches!(case, DoorCase::ResumeClose) {
                    let lost = lose_step_reply(&owner, next, direction).await?;
                    assert_eq!(map.facts().doors().revision(placement_key), 1);
                    assert!(!map.facts().base_hidden(coin_key));
                    assert_eq!(
                        owner
                            .runtime
                            .lock()
                            .await
                            .read_actor_position(deps.actor)
                            .map_err(debug)?
                            .position()
                            .x,
                        5
                    );
                    assert!(
                        owner
                            .states
                            .step_publications
                            .contains(deps.actor, next.game_session_id)
                    );

                    use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
                    let resumed = resume_same_session(
                        &owner,
                        next.game_session_id,
                        &RecoverySource::token(92)?,
                        92,
                        next.continuity.selected_capabilities.as_slice(),
                    )
                    .await?;
                    assert_eq!(
                        resumed.continuity.next_command_id,
                        lost.continuity.next_command_id
                    );
                    assert_eq!(resumed.runtime_actor, lost.runtime_actor);
                    assert_eq!(
                        resumed.continuity.connection_generation,
                        next.continuity.connection_generation + 1
                    );
                } else {
                    let (step, _) = owner
                        .paced_step(deps.actor, next.game_session_id, direction)
                        .await;
                    assert_eq!(step.disposition, StepDisposition::Moved);
                }
                assert!(
                    owner
                        .settle_step_publications(deps.actor, next.game_session_id)
                        .await
                );
                assert!(
                    owner
                        .settle_step_publications(deps.actor, next.game_session_id)
                        .await
                );
                assert!(
                    !owner
                        .states
                        .step_publications
                        .contains(deps.actor, next.game_session_id)
                );
                let moved: Vec<Vec<u8>> = sqlx::query_scalar(
                    "SELECT g.spatial_position FROM game_map_item_mint_receipts m JOIN game_item_ground_locations g USING (item_instance_id) WHERE m.definition_production_key='oteryn:item.tibia.i3031'",
                ).fetch_all(&harness.pool).await?;
                if matches!(case, DoorCase::DisplaceBlocked) {
                    // With both exits blocked the door still closes and the item stays
                    // on the doorway (`door_step_out`).
                    assert_eq!(map.facts().doors().revision(placement_key), 2);
                    assert_eq!(appearance()?, 5113);
                    assert!(!map.enterable(station_pos));
                    assert!(!map.facts().base_hidden(coin_key));
                    assert!(moved.is_empty());
                } else {
                    assert_eq!(map.facts().doors().revision(placement_key), 2);
                    assert_eq!(appearance()?, 5113);
                    assert!(!map.enterable(station_pos));
                    assert_eq!(moved.len(), 1);
                    let place = crate::durability::spell_items_abi::decode_ground_cell(&moved[0])
                        .map_err(debug)?;
                    let expected = if matches!(case, DoorCase::DisplaceEast | DoorCase::ResumeClose)
                    {
                        (7, 0, -7)
                    } else {
                        (6, 1, -7)
                    };
                    assert_eq!((place.x, place.y, place.z), expected);
                }
            }
        }
    }
    if !quest_door && !level_door && !matches!(case, DoorCase::ClientKey) {
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(deps.actor)
                .map_err(debug)?,
            before
        );
    }
    drop(owner);
    drop(authority);
    drop(seal);
    harness.cleanup().await?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

/// Close the peer before the door callback and retain the original STEP.
async fn lose_step_reply(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    direction: oteryn_protocol_oteryn::world_spatial::StepDirection,
) -> TestResult<crate::gameplay_transport::connection::AdmittedSession> {
    use crate::foundation::{MessageType, decode_wire_envelope};
    use crate::gameplay_transport::{
        connection::{ConnectionEnd, ControlLossResult, IDLE_LIVENESS, serve_admitted},
        paced_movement::{STEP_CALLBACK_BARRIER, StepCallback},
        tcp_tls::{read_frame, write_frame},
    };
    use std::{sync::Arc, time::Duration};
    use tokio::sync::Notify;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let barrier = Arc::new((Notify::new(), Notify::new()));
    let serving = STEP_CALLBACK_BARRIER.scope(
        (StepCallback::Door, Arc::clone(&barrier)),
        serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
    );
    let client = async {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        let step = oteryn_protocol_oteryn::world_spatial::encode_step_intent(direction);
        let wire = oteryn_protocol_oteryn::encode_client_command(
            admitted.continuity.connection_generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: admitted.continuity.next_command_id,
                command_type: 1,
                payload: &step,
            },
        )?;
        write_frame(&mut client, &wire).await?;
        barrier.0.notified().await;
        drop(client);
        assert_eq!(
            owner.lose_control(admitted, Duration::ZERO, None).await,
            ControlLossResult::Recorded
        );
        barrier.1.notify_one();
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, sent) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(serving, client)
    })
    .await?;
    sent?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("STEP transport ended with {end:?}").into());
    };
    assert_eq!(
        lost.continuity.next_command_id,
        admitted.continuity.next_command_id + 1
    );
    // The fixture runs loss recording concurrently with the last command. Publish
    // the returned continuity once dispatch has retained its unsent reply.
    owner
        .states
        .insert_lost(lost)
        .map_err(|()| "publish the final lost-session cursor")?;
    Ok(lost)
}

async fn seed_quest_storage(harness: &Harness) -> TestResult {
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) VALUES(encode($1,'hex')::uuid,'oteryn:quest-progress/quest/u7_2/the_queen_of_the_banshees/banshee_door','oteryn:quest.the_queen_of_the_banshees_quest',0,2)")
        .bind(id(41).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn native_client_door(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    station: WorldObjectTarget,
    quest: bool,
    right_definition: Option<std::num::NonZeroU32>,
    wrong_definition: Option<std::num::NonZeroU32>,
) -> TestResult {
    use oteryn_dev_client::client_runtime::world_interaction::{
        self, Action, Command, Selection, Target,
    };
    use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};

    if quest {
        owner.admit_quest_session(&admitted).await;
    }
    f_m06_wire_recording::with_wire_trace(owner, admitted, quest, async |mut client| {
        let initial = client.world_map_snapshot().ok_or("native door snapshot")?;
        let tile = initial
            .tiles
            .iter()
            .find(|tile| tile.position.x == 6 && tile.position.y == 0)
            .ok_or("visible doorway")?
            .position;
        let binding = (
            initial.header.content_generation,
            initial.header.bundle_digest,
            initial.header.reset_epoch,
        );
        let command = |action| Command {
            action,
            target: Target::Object(station.clone()),
            selection: Some(Selection {
                position: tile,
                binding: Some(binding),
            }),
        };
        let key_action = |definition| {
            client
                .inventory()
                .and_then(|items| {
                    items
                        .entries
                        .iter()
                        .find(|entry| Some(entry.item_definition_ref) == definition)
                })
                .map(|entry| Action::UseOn(entry.handle))
                .ok_or("visible carried key")
        };
        let (first, next, refusal, closed, open) = if quest {
            (Action::Use, Action::Use, "Use: locked", 5113, 5114)
        } else {
            (
                key_action(wrong_definition)?,
                key_action(right_definition)?,
                "Use with: wrong key",
                1628,
                1630,
            )
        };
        let before = *client.world_spatial();
        assert_eq!(
            world_interaction::send(&mut client, &command(first)).await?,
            refusal
        );
        assert_eq!(*client.world_spatial(), before);
        assert_eq!(door_pose(&client)?, (closed, 0));
        assert_eq!(
            client.step(StepDirection::West).await?.disposition,
            StepDisposition::Blocked
        );

        if quest {
            seed_quest_storage(harness).await?;
            // The live client shares the connection, so a load may find it busy.
            tokio::time::timeout(std::time::Duration::from_secs(10), async {
                loop {
                    owner.admit_quest_session(&admitted).await;
                    let loaded = {
                        let sessions = owner.states.quest_sessions.lock().map_err(debug)?;
                        sessions
                            .get(&admitted.game_session_id)
                            .and_then(|entry| entry.copy.as_ref())
                            .is_some_and(|copy| !copy.tracks().is_empty())
                    };
                    if loaded {
                        return TestResult::Ok(());
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
            })
            .await??;
        }
        // Keep the wire test independent of the owner's elapsed action clock.
        *owner.states.world_gate.lock().map_err(debug)? = Default::default();
        assert_eq!(
            world_interaction::send(&mut client, &command(next)).await?,
            if quest {
                "Use: completed"
            } else {
                "Use with: completed"
            },
        );
        wait_for_pose(&mut client, (open, 1), if quest { 6 } else { 7 }).await?;

        if quest {
            assert_eq!(
                client.step(StepDirection::East).await?.disposition,
                StepDisposition::Moved
            );
            wait_for_pose(&mut client, (closed, 2), 7).await?;
        } else {
            assert_eq!(
                client.step(StepDirection::West).await?.disposition,
                StepDisposition::Moved
            );
            wait_for_pose(&mut client, (open, 1), 6).await?;
        }
        Ok(())
    })
    .await
}

fn door_pose(client: &oteryn_session::Session<tokio::io::DuplexStream>) -> TestResult<(u16, u64)> {
    use oteryn_protocol_oteryn::world_map::MapOrigin;
    client
        .world_map_snapshot()
        .ok_or("native map")?
        .tiles
        .iter()
        .find(|tile| tile.position.x == 6 && tile.position.y == 0)
        .and_then(|tile| {
            tile.items.iter().find_map(|item| match item.origin {
                MapOrigin::BaseOrdinal {
                    ordinal: 1,
                    object_revision,
                } => Some((item.appearance_id, object_revision)),
                _ => None,
            })
        })
        .ok_or_else(|| "visible door pose".into())
}

async fn wait_for_pose(
    client: &mut oteryn_session::Session<tokio::io::DuplexStream>,
    pose: (u16, u64),
    x: i32,
) -> TestResult {
    while door_pose(client)? != pose || client.world_spatial().actor_position.x != x {
        client
            .wait_for_events(std::time::Duration::from_secs(5))
            .await?;
    }
    assert_eq!(client.world_spatial().actor_position.y, 0);
    Ok(())
}

/// The first use reads the bag. Each later one finds the write connection taken.
async fn key_from_memory(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
    open: &UseIntent,
    revision: impl Fn() -> u64,
) -> TestResult {
    use crate::durability::observe_passes;
    use crate::gameplay_transport::channel_journal::{ChannelJournal, Timing, tests::rules};
    let fence = command.item_fence.ok_or("key fence")?;
    let key = Some(ItemKey::Instance(id(71)));
    let journal = std::sync::Arc::new(ChannelJournal::new(
        true,
        fence.runtime_scope,
        fence.scope_ownership_generation,
        rules(),
        Timing::default(),
    ));
    owner
        .states
        .journal
        .set(std::sync::Arc::clone(&journal))
        .map_err(|_| "one list for one Channel")?;
    let saved = crate::durability::channel_batch::SaveSession::of(&fence);
    let (bag, passes) = observe_passes(owner.carried_copy(&journal, saved, fence)).await;
    assert!(bag.is_some() && passes > 0, "the cold control");

    owner.root.await_ready().await.map_err(debug)?;
    let held =
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready()).map_err(debug)?;
    let ((opened, again, foreign), passes) = observe_passes(async {
        let opened = owner
            .use_map_object_from_memory(actor, command, open, key, None)
            .await;
        // The lost answer: the same command does not close the door.
        let again = owner
            .use_map_object_from_memory(actor, command, open, key, None)
            .await;
        // A key that the Character does not carry is no key for memory.
        let foreign = owner
            .use_map_object_from_memory(
                actor,
                UseCommand {
                    command_id: command.command_id + 1,
                    ..command
                },
                open,
                Some(ItemKey::Instance(id(72))),
                None,
            )
            .await;
        (opened, again, foreign)
    })
    .await;
    drop(held);
    assert_eq!(passes, 0);
    let disposition = |outcome: Option<_>| {
        outcome
            .map(|outcome: crate::gameplay_transport::connection::UseOutcome| outcome.disposition)
    };
    assert_eq!(disposition(opened), Some(UseDisposition::Committed));
    assert_eq!(disposition(again), Some(UseDisposition::Committed));
    assert_eq!(disposition(foreign), None);
    assert_eq!(revision(), 1);
    Ok(())
}
