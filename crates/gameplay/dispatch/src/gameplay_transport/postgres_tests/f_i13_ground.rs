use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use std::num::NonZeroU64;

#[derive(Clone, Copy)]
enum Case {
    Coveted,
    Anniversary,
    Special,
}

impl Case {
    fn key(self) -> &'static str {
        match self {
            Self::Coveted => "oteryn:item.tibia.i43895",
            Self::Anniversary => "oteryn:item.tibia.i39704",
            Self::Special => "oteryn:item.tibia.i37457",
        }
    }
}

#[test]
fn f_i13_coveted_bag_on_ground_is_refused_without_minting() -> TestResult {
    run_case(
        Case::Coveted,
        "f_i13_coveted_bag_on_ground_is_refused_without_minting",
    )
}

#[test]
fn f_i13_ground_anniversary_box_delivers_exact_order_to_backpack() -> TestResult {
    run_case(
        Case::Anniversary,
        "f_i13_ground_anniversary_box_delivers_exact_order_to_backpack",
    )
}

#[test]
fn f_i13_ground_special_box_places_gift_on_source_tile() -> TestResult {
    run_case(
        Case::Special,
        "f_i13_ground_special_box_places_gift_on_source_tile",
    )
}

fn run_case(case: Case, name: &'static str) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let harness =
                    Harness::create_with_admission_seed(admin, "i13_ground", true, false).await?;
                let result = exercise(&harness, case).await;
                harness.cleanup().await?;
                result
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "I13 ground case panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn exercise(harness: &Harness, case: Case) -> TestResult {
    let key = case.key();
    super::reset();
    prepare_current_session(harness).await?;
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
    let oven = "oteryn:item.tibia.i2535";
    let bag = "oteryn:item.tibia.i2854";
    let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
    let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
        (bag, reference(bag).ok_or("bag")?.get() - 1),
        (oven, reference(oven).ok_or("oven")?.get() - 1),
    );
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let map = crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: crate::map::overlay::TilePos {
                x: 6,
                y: 0,
                floor: -7,
            },
        },
        deps.admitted.world_id,
        deps.admitted.channel_id,
        |key| {
            let policy = native.item_policy(key, "definition-r1")?.record();
            let crate::content::ReferenceItemField::Known(physical) = &policy.semantics.physical
            else {
                return None;
            };
            Some(crate::map::facts::ItemDefinition {
                reference: reference(key)?,
                solid: policy.attributes.blocks_movement,
                blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                pickupable: physical.pickupable == crate::content::ReferenceItemField::Known(true),
                door: false,
            })
        },
    )
    .map_err(debug)?;
    let cells = map
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let bundle_room = super::rust_lottery_fixtures::bundle_action_room(
        pin.qualified_room(),
        &map,
        deps.admitted.world_id,
        &cells,
    )?;
    let content_pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        bundle_room.frame_binding().digest(),
        bundle_room.map_revision_digest(),
        (6, 0, 7),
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
                x: 6,
                y: 0,
                floor: 7,
            },
        )
        .map_err(debug)?;
    runtime
        .bind_attacker_lease(
            deps.actor,
            deps.admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                2,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let mut owner = deps.owner(harness, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&bundle_room));
    deps.initialize(&owner).await;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?
            .0;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
    super::item_look_fixtures::seed_main_backpack(harness, &[(key, 1)]).await?;
    let source = id(71);
    let target = {
        let runtime = owner.runtime.lock().await;
        crate::durability::item_loop_move::LoopGround::from_native_owner(
            &bundle_room,
            &runtime,
            MovementLocalPosition {
                x: 6,
                y: 0,
                floor: 7,
            },
            &crate::map::overlay::map_revision(&base),
        )
        .map_err(debug)?
    };
    // Historical fixture data: real qualified Ground placement and distinct UUIDv7 roots.
    // The source gets the last sequence ordinal so it is a visible top-level map item.
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let source_ref = [
        crate::durability::item_loop_move::ITEM_LOOP_DROP_REF_PREFIX,
        id(79).as_slice(),
    ]
    .concat();
    sqlx::query(
        "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(source.as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,content_revision,native_room_placement_context,stack_ordinal) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,$4,$5,$6,$7,$8,nextval('game_item_ground_stack_ordinal_seq'))")
            .bind(source.as_slice()).bind(id(42).as_slice()).bind(id(43).as_slice()).bind(&target.spatial_position).bind(&source_ref)
            .bind(&target.map_revision).bind(&target.content_revision).bind(&target.placement_context).execute(&mut *tx).await?;
    tx.commit().await?;
    let source_location: (Vec<u8>, i64) = sqlx::query_as(
        "SELECT spatial_position,stack_ordinal FROM game_item_ground_locations WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(source.as_slice()).fetch_one(&harness.pool).await?;
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 12, 15, 18])
            .ok_or("ground USE capabilities")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let command_id = admitted.continuity.next_command_id;
    let (_, result, _) = super::rust_lottery_fixtures::exchange(
        &owner,
        admitted,
        command_id,
        &payload,
        reference(key),
        None,
    )
    .await?;
    let carried: Vec<(String, i64, String)> = sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity,e.placement_ordinal::text FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id) WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY e.placement_ordinal",
    ).bind(id(70).as_slice()).fetch_all(&harness.pool).await?;
    let ground: Vec<(String, i64, Vec<u8>, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity,g.spatial_position,g.stack_ordinal FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id) ORDER BY g.stack_ordinal",
    ).fetch_all(&harness.pool).await?;
    let receipts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_item_consume_transform_records), (SELECT count(*) FROM game_item_craft_records), (SELECT count(*) FROM game_item_audit_outbox)",
    ).fetch_one(&harness.pool).await?;
    let source_state: (i64, i16) = sqlx::query_as(
        "SELECT quantity,lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(source.as_slice()).fetch_one(&harness.pool).await?;

    match case {
        Case::Coveted => {
            assert_eq!(result, UseDisposition::StaleState);
            assert_eq!(source_state, (1, 1));
            assert_eq!(
                ground,
                [(key.to_string(), 1, source_location.0, source_location.1)]
            );
            assert!(carried.is_empty());
            assert_eq!(receipts, (0, 0, 0));
            let instances: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_instances")
                .fetch_one(&harness.pool)
                .await?;
            assert_eq!(instances, 2);
        }
        Case::Anniversary => {
            // Crystal 201189f8 data/scripts/actions/items/anniversary_reward_boxes.lua:2–10,65–70.
            assert_eq!(result, UseDisposition::Committed);
            assert_eq!(source_state, (0, 2));
            assert!(ground.is_empty());
            let expected: Vec<_> = [37533, 37530, 37531, 37532, 37461, 37463, 37467, 37468]
                .into_iter()
                .enumerate()
                .map(|(offset, item)| {
                    (
                        format!("oteryn:item.tibia.i{item}"),
                        1,
                        (offset + 1).to_string(),
                    )
                })
                .collect();
            assert_eq!(carried, expected);
            assert_eq!(receipts, (1, 0, 1));
        }
        Case::Special => {
            // Crystal 201189f8 data-global/scripts/actions/other/special_boxes.lua:2–7,114–122.
            assert_eq!(result, UseDisposition::Committed);
            assert_eq!(source_state, (0, 2));
            assert!(carried.is_empty());
            let [gift] = ground.as_slice() else {
                return Err("expected one supernatural box gift on the source tile".into());
            };
            assert_eq!(gift.1, 1);
            assert_eq!(gift.2, source_location.0);
            assert_eq!(gift.3, source_location.1 + 1);
            assert_eq!(gift.0, "oteryn:item.tibia.i37574");
            assert_eq!(receipts, (1, 0, 1));
        }
    }
    Ok(())
}
