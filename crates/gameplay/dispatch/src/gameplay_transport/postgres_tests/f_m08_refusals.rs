use super::fixture::{Harness, debug, id, run};
use super::item_craft_fixtures::exchange;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::map::view::MapFacts;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};

const SCYTHE: &str = "oteryn:item.tibia.i3453";
const FOOD: &str = "oteryn:item.tibia.i3577";

#[derive(Clone, Copy)]
enum Setup {
    Ordinary,
    Reserved,
    StaleFence,
    NoItemIndex,
}

#[test]
fn m08_missing_and_wrong_tools_leave_terrain_and_harvest_unchanged() -> TestResult {
    let name = "m08_missing_and_wrong_tools_leave_terrain_and_harvest_unchanged";
    run_case(
        name,
        6,
        3653,
        Setup::Ordinary,
        &[
            (None, UseDisposition::StaleState),
            (Some(FOOD), UseDisposition::NothingToUse),
        ],
    )
}

#[test]
fn m08_unsupported_target_leaves_terrain_and_harvest_unchanged() -> TestResult {
    run_case(
        "m08_unsupported_target_leaves_terrain_and_harvest_unchanged",
        6,
        867,
        Setup::Ordinary,
        &[(Some(SCYTHE), UseDisposition::NothingToUse)],
    )
}

#[test]
fn m08_out_of_range_tool_leaves_terrain_and_harvest_unchanged() -> TestResult {
    run_case(
        "m08_out_of_range_tool_leaves_terrain_and_harvest_unchanged",
        3,
        3653,
        Setup::Ordinary,
        &[(Some(SCYTHE), UseDisposition::TooFar)],
    )
}

#[test]
fn m08_reserved_scythe_cannot_harvest() -> TestResult {
    run_case(
        "m08_reserved_scythe_cannot_harvest",
        6,
        3653,
        Setup::Reserved,
        &[(Some(SCYTHE), UseDisposition::Rejected)],
    )
}

#[test]
fn m08_stale_fence_cannot_read_inventory_or_harvest() -> TestResult {
    run_case(
        "m08_stale_fence_cannot_read_inventory_or_harvest",
        6,
        3653,
        Setup::StaleFence,
        &[(Some(SCYTHE), UseDisposition::Rejected)],
    )
}

#[test]
fn m08_unavailable_item_index_refuses_harvest() -> TestResult {
    run_case(
        "m08_unavailable_item_index_refuses_harvest",
        6,
        3653,
        Setup::NoItemIndex,
        &[(Some(SCYTHE), UseDisposition::Rejected)],
    )
}

fn run_case(
    name: &'static str,
    start_x: u16,
    before: u16,
    setup: Setup,
    cases: &'static [(Option<&'static str>, UseDisposition)],
) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(64 << 20)
        .spawn(move || scenario(start_x, before, setup, cases).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "M08 refusal thread panicked")??;
    println!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(
    start_x: u16,
    before: u16,
    setup: Setup,
    cases: &[(Option<&str>, UseDisposition)],
) -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "m08_refusals", true, false).await?;
        super::reset();
        prepare_current_session(&harness).await?;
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
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native gameplay")?;
        let index = native.item_index().ok_or("item index")?;
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let bag = "oteryn:item.tibia.i2854";
        let target = format!("oteryn:item.tibia.i{before}");
        let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
            (bag, reference(bag).ok_or("bag reference")?.get() - 1),
            (
                &target,
                reference(&target).ok_or("target reference")?.get() - 1,
            ),
        );
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let boot_pins = crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: crate::map::overlay::TilePos {
                x: start_x,
                y: 0,
                floor: -7,
            },
        };
        // The production boot policy: an unknown fact blocks and is not pickupable.
        let definitions = |key: &str| {
            let policy = native.item_policy(key, "definition-r1").map(|p| p.record());
            Some(crate::map::facts::ItemDefinition {
                reference: reference(key)?,
                solid: policy.and_then(|p| p.attributes.blocks_movement),
                blocks_projectile: policy.and_then(|p| p.attributes.blocks_projectile).unwrap_or(true),
                pickupable: policy.is_some_and(|p| matches!(&p.semantics.physical, crate::content::ReferenceItemField::Known(physical) if physical.pickupable == crate::content::ReferenceItemField::Known(true))),
                door: false,
            })
        };
        let map = crate::map::boot::boot(
            &bytes,
            &boot_pins,
            deps.admitted.world_id,
            deps.admitted.channel_id,
            definitions,
        )
        .map_err(debug)?;
        let cells = map
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let content_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            (i32::from(start_x), 0, 7),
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
                    x: i32::from(start_x),
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let without_index = matches!(setup, Setup::NoItemIndex)
            .then(|| crate::content::native_gameplay::test_support::activated_with_item_keys(None));
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        owner.reset_epoch = 0;
        owner.movement_cells = (&cells).into();

        deps.initialize(&owner).await;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;

        super::item_look_fixtures::seed_main_backpack(&harness, &[(SCYTHE, 1), (FOOD, 1)]).await?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
                .ok_or("craft capabilities")?;

        if matches!(setup, Setup::Reserved) {
            let runtime = owner.runtime.lock().await;
            owner
                .states
                .player_trades
                .fixture_open_offer(
                    &runtime,
                    admitted.game_session_id,
                    id(71),
                    owner.owner_now().get() / 1_000,
                )
                .ok_or("reserve scythe in the trade offer")?;
        }

        let target_pos = crate::map::overlay::TilePos {
            x: 7,
            y: 0,
            floor: -7,
        };
        let key = crate::map::view::placement_key(target_pos, 1).ok_or("target placement")?;
        let mut placement = map.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let intent = UseIntent {
            target: UseTarget::Item(
                std::num::NonZeroU64::new(u64::from(u32::MAX)).ok_or("source")?,
            ),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                placement,
                expected_revision: 0,
            })),
            use_with_position: None,
        };
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        if let Some(controller) = &without_index {
            let active = controller
                .active()
                .ok_or("generation without an item index")?;
            assert!(
                active
                    .native_gameplay()
                    .ok_or("native gameplay")?
                    .item_index()
                    .is_none()
            );
            owner.active_generation = Some(active);
        }

        for (offset, (source, expected)) in cases.iter().enumerate() {
            let current_source = source
                .map(|item| reference(item).ok_or("source reference"))
                .transpose()?;
            let command_id = u64::try_from(offset)? + 1;
            let disposition = if matches!(setup, Setup::StaleFence | Setup::NoItemIndex) {
                // Snapshot admission itself requires current inventory authority and an item
                // index. Inject the stale fence or index-less generation at the craft caller.
                let mut command_fence = fence;
                if matches!(setup, Setup::StaleFence) {
                    command_fence.character_lease_generation += 1;
                }
                owner
                    .use_craft(
                        deps.actor,
                        UseCommand {
                            game_session_id: admitted.game_session_id,
                            command_id,
                            item_fence: Some(command_fence),
                        },
                        intent.clone(),
                        Some(crate::gameplay_transport::item_view::ItemKey::Instance(id(
                            71,
                        ))),
                        None,
                    )
                    .await
                    .ok_or("craft route did not settle")?
                    .disposition
            } else {
                let (next, disposition, _) =
                    exchange(&owner, admitted, command_id, &payload, current_source).await?;
                admitted = next;
                disposition
            };
            assert_eq!(
                disposition, *expected,
                "source {source:?} on target {before}"
            );
            assert_eq!(map.facts().pinned().object_revision(key), 0);
            let durable: (i64, i64, i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM game_terrain_tool_transforms),
                        (SELECT count(*) FROM game_terrain_tool_receipts),
                        (SELECT count(*) FROM game_item_craft_records),
                        (SELECT coalesce(sum(quantity), 0)::bigint FROM game_item_instances
                         WHERE definition_production_key = 'oteryn:item.tibia.i3605' AND lifecycle = 1)",
            )
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(durable, (0, 0, 0, 0));
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}
