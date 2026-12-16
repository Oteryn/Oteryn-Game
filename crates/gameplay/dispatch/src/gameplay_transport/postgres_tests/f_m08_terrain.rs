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
    InventoryUnavailable,
    Donor(DonorCase),
    Jammed { tool: u16, successor: u16 },
    NativeClient,
    NativeMapRotation,
    LostHarvestAck,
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

#[test]
fn m08_unavailable_inventory_refuses_harvest() -> TestResult {
    run_case(
        "m08_unavailable_inventory_refuses_harvest",
        6,
        3653,
        Setup::InventoryUnavailable,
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
    with_postgres(name, move || scenario(start_x, before, setup, cases))
}

fn with_postgres(
    name: &'static str,
    case: impl FnOnce() -> TestResult + Send + 'static,
) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(64 << 20)
        .spawn(move || case().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "M08 scenario thread panicked")??;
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
            Harness::create_with_admission_seed(admin, "m08_terrain", true, false).await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let recovery = if matches!(setup, Setup::LostHarvestAck) {
            Some(super::house_transfer_fixtures::RecoverySource::start(&harness).await?)
        } else {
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
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native gameplay")?;
        let index = native.item_index().ok_or("item index")?;
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let bag = "oteryn:item.tibia.i2854";
        let target = format!("oteryn:item.tibia.i{before}");
        let (mut bytes, mut pins) = crate::map::boot::tests::bundle_with_item_ids(
            (bag, reference(bag).ok_or("bag reference")?.get() - 1),
            (
                &target,
                reference(&target).ok_or("target reference")?.get() - 1,
            ),
        );
        let action = match setup {
            Setup::Donor(case) => case.action,
            _ => None,
        };
        if action.is_some() || matches!(setup, Setup::LostHarvestAck) {
            let mut bundle = oteryn_world_bundle::bundle::read(&bytes)?;
            let sector = bundle.sectors.first_mut().ok_or("terrain sector")?;
            let tile = sector
                .tiles
                .iter_mut()
                .find(|tile| tile.x == 7 && tile.y == 0)
                .ok_or("terrain tile")?;
            tile.items.last_mut().ok_or("terrain item")?.attrs.action = action;
            if matches!(setup, Setup::LostHarvestAck) {
                let mut second = tile.clone();
                second.y = 1;
                sector.tiles.push(second);
            }
            bytes = oteryn_world_bundle_compiler::bundle::write_with_npcs(
                &bundle.manifest,
                &bundle.sectors,
                &bundle.spawns,
                &bundle.npcs,
            )?;
            pins.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
        }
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
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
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
        if matches!(setup, Setup::Donor(_) | Setup::Jammed { .. }) {
            use crate::foundation::{CharacterId, CharacterLease};
            // Multi-tools try rope first. Its PvP refresh requires the committed actor lease
            // that normal admission binds, and this fixture installs the actor directly.
            owner
                .runtime
                .lock()
                .await
                .bind_attacker_lease(
                    deps.actor,
                    deps.admitted.game_session_id,
                    CharacterLease::new(
                        CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
        }
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;

        let jammed_tool_key = match setup {
            Setup::Jammed { tool, .. } => format!("oteryn:item.tibia.i{tool}"),
            _ => String::new(),
        };
        let tool = match setup {
            Setup::Donor(case) => case.tool,
            Setup::Jammed { .. } => &jammed_tool_key,
            _ => SCYTHE,
        };
        super::item_look_fixtures::seed_main_backpack(&harness, &[(tool, 1), (FOOD, 1)]).await?;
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
            target: if matches!(setup, Setup::Reserved) {
                UseTarget::ItemByDefinition(reference(SCYTHE).ok_or("reserved scythe definition")?)
            } else {
                UseTarget::Item(std::num::NonZeroU64::new(u64::from(u32::MAX)).ok_or("source")?)
            },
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
            let disposition = if matches!(
                setup,
                Setup::StaleFence | Setup::NoItemIndex | Setup::InventoryUnavailable
            ) {
                // Snapshot admission itself requires current inventory authority and an item
                // index. Inject the stale fence or index-less generation at the craft caller.
                let mut command_fence = fence;
                if matches!(setup, Setup::StaleFence) {
                    command_fence.character_lease_generation += 1;
                }
                if matches!(setup, Setup::InventoryUnavailable) {
                    // The isolated fixture database can still read receipts while its
                    // carried-inventory query cannot read one of its joined tables.
                    sqlx::query("ALTER TABLE game_item_keys RENAME TO m08_unavailable_item_keys")
                        .execute(&harness.pool)
                        .await?;
                }
                // The non-rope definition selector reaches terrain without attempting a
                // handle-based inventory read in the preceding enchantment and rope routes.
                let outcome = owner
                    .use_craft(
                        deps.actor,
                        UseCommand {
                            game_session_id: admitted.game_session_id,
                            command_id,
                            item_fence: Some(command_fence),
                        },
                        UseIntent {
                            target: UseTarget::ItemByDefinition(
                                current_source.ok_or("scythe definition")?,
                            ),
                            ..intent.clone()
                        },
                        None,
                        None,
                    )
                    .await;
                if matches!(setup, Setup::InventoryUnavailable) {
                    sqlx::query("ALTER TABLE m08_unavailable_item_keys RENAME TO game_item_keys")
                        .execute(&harness.pool)
                        .await?;
                }
                outcome.ok_or("terrain route fell through")?.disposition
            } else {
                let source_handle = if matches!(setup, Setup::Reserved) {
                    None
                } else {
                    current_source
                };
                let (next, disposition, _) =
                    exchange(&owner, admitted, command_id, &payload, source_handle).await?;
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
        match setup {
            Setup::Donor(case) => {
                prove_donor_case(
                    &owner,
                    &harness,
                    admitted,
                    &payload,
                    reference(tool).ok_or("donor tool definition")?,
                    case,
                )
                .await?;
            }
            Setup::Jammed {
                tool: source,
                successor,
            } => {
                super::item_look_fixtures::force_seeded_tool_jam(
                    &harness,
                    admitted.game_session_id,
                    1,
                    71,
                )
                .await?;
                let (_, result, _) = exchange(
                    &owner,
                    admitted,
                    1,
                    &payload,
                    Some(reference(tool).ok_or("multi-tool definition")?),
                )
                .await?;
                assert_eq!(result, UseDisposition::Committed, "tool {source}");
                let receipt: (i64, i64, i64) = sqlx::query_as(
                    "SELECT (effects->'timed_output'->>'duration_ms')::bigint,
                            (effects->'timed_output'->>'decay_to')::bigint,
                            (SELECT count(*) FROM game_terrain_tool_transforms)
                     FROM game_item_consume_transform_records WHERE recipe = 'oteryn:tool.secret-agent-jam'",
                ).fetch_one(&harness.pool).await?;
                assert_eq!(receipt, (60_000, i64::from(source), 0));
                let custody: (i64, i64) = sqlx::query_as(
                    "SELECT coalesce(sum(quantity) FILTER (WHERE definition_production_key = $1), 0)::bigint,
                            coalesce(sum(quantity) FILTER (WHERE definition_production_key = $2), 0)::bigint
                     FROM game_item_instances WHERE lifecycle = 1",
                ).bind(tool).bind(format!("oteryn:item.tibia.i{successor}")).fetch_one(&harness.pool).await?;
                assert_eq!(custody, (0, 1));
                assert_eq!(map.facts().pinned().object_revision(key), 0);
            }
            Setup::LostHarvestAck => {
                prove_harvest_recovery(&owner, &harness, admitted, &intent, reference).await?;
            }
            Setup::NativeClient => {
                native_client_use(&owner, admitted, &intent, reference, false, None).await?;
            }
            Setup::NativeMapRotation => {
                native_client_use(&owner, admitted, &intent, reference, false, Some(&harness)).await?;
            }
            _ => {}
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[derive(Clone, Copy)]
struct DonorCase {
    tool: &'static str,
    target: u16,
    action: Option<u16>,
    after: u16,
    decay: &'static [(i64, i64)],
    yield_item: Option<&'static str>,
}

#[test]
fn m08_crystal_tool_modes_preserve_transforms_yields_and_regrowth_order() -> TestResult {
    // Crystal 201189f8 data-global/scripts/lib/register_actions.lua:6,413-415,633-636,864-868,946-955,1035-1049,
    // data/scripts/actions/tools/sickle.lua:3-13, and data/items/items.xml:
    // 999-1006,3010-3013,11551-11560,11670-11673,14996-15028,35283-35291.
    // https://tibia.fandom.com/wiki/Sugar_Cane describes the fire -> burnt -> harvested order.
    // The shared action chains are in data/scripts/actions/tools/
    // sneaky_stabber_of_eliteness.lua:8-19, squeezing_gear_of_girlpower.lua:18-30,
    // and whacking_driller_of_fate.lua:8-20.
    let cases = [
        DonorCase {
            tool: "oteryn:item.tibia.i3457",
            target: 867,
            action: None,
            after: 868,
            decay: &[(867, 600_000)],
            yield_item: None,
        },
        DonorCase {
            tool: "oteryn:item.tibia.i3456",
            target: 593,
            action: None,
            after: 594,
            decay: &[(593, 60_000)],
            yield_item: None,
        },
        DonorCase {
            tool: "oteryn:item.tibia.i3308",
            target: 3696,
            action: None,
            after: 3695,
            decay: &[(3696, 300_000)],
            yield_item: None,
        },
        DonorCase {
            tool: "oteryn:item.tibia.i3308",
            target: 17153,
            action: None,
            after: 17151,
            decay: &[(17152, 21_600_000), (17153, 21_600_000)],
            yield_item: None,
        },
        DonorCase {
            tool: "oteryn:item.tibia.i3304",
            target: 4848,
            action: Some(40041),
            after: 3134,
            decay: &[(4848, 180_000)],
            yield_item: None,
        },
        DonorCase {
            tool: "oteryn:item.tibia.i9598",
            target: 4848,
            action: Some(40041),
            after: 3134,
            decay: &[(4848, 180_000)],
            yield_item: None,
        },
        DonorCase {
            tool: "oteryn:item.tibia.i9594",
            target: 593,
            action: None,
            after: 594,
            decay: &[(593, 60_000)],
            yield_item: None,
        },
        DonorCase {
            tool: SCYTHE,
            target: 3653,
            action: None,
            after: 3651,
            decay: &[(3652, 240_000), (3653, 240_000)],
            yield_item: Some("oteryn:item.tibia.i3605"),
        },
        DonorCase {
            tool: "oteryn:item.tibia.i9596",
            target: 3653,
            action: None,
            after: 3651,
            decay: &[(3652, 240_000), (3653, 240_000)],
            yield_item: Some("oteryn:item.tibia.i3605"),
        },
        DonorCase {
            tool: SCYTHE,
            target: 5464,
            action: None,
            after: 5463,
            decay: &[],
            yield_item: Some("oteryn:item.tibia.i5466"),
        },
        DonorCase {
            tool: "oteryn:item.tibia.i3293",
            target: 5463,
            action: None,
            after: 5462,
            decay: &[(5470, 240_000), (5465, 240_000)],
            yield_item: Some("oteryn:item.tibia.i5466"),
        },
        DonorCase {
            tool: "oteryn:item.tibia.i9596",
            target: 5463,
            action: None,
            after: 5462,
            decay: &[(5470, 240_000), (5465, 240_000)],
            yield_item: Some("oteryn:item.tibia.i5466"),
        },
    ];
    with_postgres(
        "m08_crystal_tool_modes_preserve_transforms_yields_and_regrowth_order",
        move || {
            for case in cases {
                scenario(6, case.target, Setup::Donor(case), &[])?;
            }
            Ok(())
        },
    )
}

#[test]
fn m08_secret_agent_modes_jam_before_transforming_and_schedule_one_minute_cooldown() -> TestResult {
    // Crystal 201189f8 data/scripts/actions/tools/sneaky_stabber_of_eliteness.lua:8-28,
    // squeezing_gear_of_girlpower.lua:18-38, whacking_driller_of_fate.lua:8-28,
    // and data/items/items.xml:25833-25859.
    with_postgres(
        "m08_secret_agent_modes_jam_before_transforming_and_schedule_one_minute_cooldown",
        || {
            for (tool, successor, target) in
                [(9594, 9595, 3696), (9596, 9597, 3653), (9598, 9599, 3696)]
            {
                scenario(6, target, Setup::Jammed { tool, successor }, &[])?;
            }
            Ok(())
        },
    )
}

async fn prove_donor_case(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    admitted: super::AdmittedSession,
    payload: &[u8],
    tool_ref: std::num::NonZeroU32,
    case: DonorCase,
) -> TestResult {
    // A range bounded by database time before and after the command avoids clock skew.
    let clock = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint",
        )
        .fetch_one(&harness.pool)
        .await
    };
    let earliest = clock().await?;
    let (_, disposition, _) = exchange(owner, admitted, 1, payload, Some(tool_ref)).await?;
    let latest = clock().await?;
    assert_eq!(
        disposition,
        UseDisposition::Committed,
        "{} on {}",
        case.tool,
        case.target
    );
    let (state, revision, states, delays, deadline): (i64, i64, Vec<i64>, Vec<i64>, Option<i64>) =
        sqlx::query_as("SELECT state_item_id,object_revision,decay_states,decay_delays,decay_at_unix_ms FROM game_terrain_tool_transforms")
            .fetch_one(&harness.pool).await?;
    assert_eq!((state, revision), (i64::from(case.after), 1));
    assert_eq!(
        states.into_iter().zip(delays).collect::<Vec<_>>(),
        case.decay
    );
    if let Some((_, delay)) = case.decay.first() {
        assert!(
            deadline
                .is_some_and(|deadline| (earliest + delay..=latest + delay).contains(&deadline))
        );
    } else {
        assert_eq!(deadline, None);
    }
    let quantities: (i64, i64) = sqlx::query_as(
        "SELECT coalesce(sum(quantity) FILTER (WHERE definition_production_key = $1), 0)::bigint,
                coalesce(sum(quantity) FILTER (WHERE definition_production_key = $2), 0)::bigint
         FROM game_item_instances WHERE lifecycle = 1",
    )
    .bind(case.tool)
    .bind(case.yield_item)
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(quantities, (1, i64::from(case.yield_item.is_some())));
    for (step, (appearance, _)) in case.decay.iter().enumerate() {
        sqlx::query("UPDATE game_terrain_tool_transforms SET decay_at_unix_ms=floor(extract(epoch FROM clock_timestamp())*1000)::bigint-1")
            .execute(&harness.pool).await?;
        owner.refresh_terrain_tools().await;
        let state: (i64, i64, bool) = sqlx::query_as(
            "SELECT state_item_id, object_revision, decay_at_unix_ms IS NULL FROM game_terrain_tool_transforms"
        ).fetch_one(&harness.pool).await?;
        assert_eq!(
            state,
            (
                *appearance,
                i64::try_from(step)? + 2,
                step + 1 == case.decay.len()
            )
        );
    }
    Ok(())
}

/// Keep the actual length-prefixed frames the native session consumed.
struct CapturedConnection {
    stream: tokio::io::DuplexStream,
    sent: Vec<u8>,
}

impl tokio::io::AsyncRead for CapturedConnection {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buffer: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().stream).poll_read(cx, buffer)
    }
}

impl tokio::io::AsyncWrite for CapturedConnection {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        bytes: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        let written = std::pin::Pin::new(&mut this.stream).poll_write(cx, bytes);
        if let std::task::Poll::Ready(Ok(count)) = written {
            this.sent.extend_from_slice(&bytes[..count]);
        }
        written
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().stream).poll_flush(cx)
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().stream).poll_shutdown(cx)
    }
}

fn expected_wire_replies(mut frames: &[u8], lose_ack: bool) -> TestResult {
    use oteryn_protocol_oteryn::{
        CommandStatus, MessageType, decode_command_result, decode_wire_envelope,
        world_object::decode_use_result,
    };
    let mut replies = Vec::new();
    while !frames.is_empty() {
        let prefix = frames.get(..4).ok_or("captured frame length")?;
        let size = usize::try_from(u32::from_be_bytes(prefix.try_into()?))?;
        let (payload, rest) = frames[4..]
            .split_at_checked(size)
            .ok_or("truncated frame capture")?;
        frames = rest;
        let envelope = decode_wire_envelope(payload)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            replies.push((
                result.command_id,
                result.status,
                decode_use_result(result.payload).map_err(debug)?,
            ));
        }
    }
    if lose_ack {
        assert!(
            replies.is_empty(),
            "the original connection sent no USE result"
        );
    } else {
        assert_eq!(
            replies,
            [
                (1, CommandStatus::Accepted, UseDisposition::NothingToUse),
                (2, CommandStatus::Accepted, UseDisposition::Committed),
            ]
        );
    }
    Ok(())
}

async fn native_client_use(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: super::AdmittedSession,
    intent: &UseIntent,
    reference: impl Fn(&str) -> Option<std::num::NonZeroU32>,
    lose_ack: bool,
    rotation_harness: Option<&Harness>,
) -> TestResult<(super::AdmittedSession, Vec<u8>, u64)> {
    use crate::gameplay_transport::{
        connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted},
        tcp_tls::{read_frame, write_frame},
    };
    use oteryn_dev_client::client_runtime::world_interaction::{
        Action, Command, Response, Selection, Target, send_framed_response,
    };
    use oteryn_dev_client::native_session as client;
    use oteryn_protocol_oteryn::{
        MessageType, ServerAcceptedValue, decode_wire_envelope, encode_server_accepted,
    };
    use std::time::Duration;

    let (wire, stream) = tokio::io::duplex(1 << 20);
    let mut server = CapturedConnection {
        stream: wire,
        sent: Vec::new(),
    };
    let serving = async {
        let frame = read_frame(&mut server).await?;
        assert_eq!(
            decode_wire_envelope(&frame)?.message_type(),
            MessageType::ClientBootstrap
        );
        write_frame(
            &mut server,
            &encode_server_accepted(&ServerAcceptedValue {
                game_session_id: admitted.game_session_id,
                world_id: admitted.world_id,
                channel_id: admitted.channel_id,
                connection_generation: admitted.continuity.connection_generation,
                current_server_sequence: admitted.continuity.server_sequence,
                next_command_id: admitted.continuity.next_command_id,
                schema_revision: 1,
                selected_capabilities: admitted.continuity.selected_capabilities.as_slice(),
            })?,
        )
        .await?;
        let serving = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
        let end = if lose_ack {
            crate::durability::item_craft::lose_item_craft_ack(serving).await
        } else {
            serving.await
        };
        let capture = std::mem::take(&mut server.sent);
        drop(server);
        if rotation_harness.is_none() {
            expected_wire_replies(&capture, lose_ack)?;
        }
        match end {
            ConnectionEnd::AdmittedThenDisconnected(retained) => {
                Ok::<_, Box<dyn std::error::Error>>(retained)
            }
            _ => Err(format!("M08 connection ended: {end:?}").into()),
        }
    };
    let driving = async {
        let mut session = client::Session::admit(
            stream,
            client::Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: oteryn_protocol_oteryn::CharacterId::decode(&id(41))
                    .map_err(debug)?,
                admission_material: b"committed fixture admission",
                client_build_id: "m08-harvest",
                supported_capabilities: client::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(10),
            },
        )
        .await?;
        if let Some(harness) = rotation_harness {
            return native_map_rotation(&mut session, owner, harness, &reference).await;
        }
        let inventory = session.inventory().ok_or("admitted inventory")?.clone();
        let map = session.world_map_snapshot().ok_or("admitted map")?;
        let Some(MapUseTarget::Object(target)) = &intent.use_with_map_item else {
            return Err("native wheat target must be a fixed map object".into());
        };
        let command = |tool| {
            let def = reference(tool).ok_or("tool reference")?;
            let handle = inventory
                .entries
                .iter()
                .find(|item| item.item_definition_ref == def)
                .ok_or("tool in admitted inventory")?
                .handle;
            Ok::<_, Box<dyn std::error::Error>>(Command {
                action: Action::UseOn(handle),
                target: Target::Object(target.clone()),
                selection: Some(Selection {
                    position: client::ActorPosition {
                        x: 7,
                        y: 0,
                        floor: 7,
                    },
                    binding: Some((
                        map.header.content_generation,
                        map.header.bundle_digest,
                        map.header.reset_epoch,
                    )),
                }),
            })
        };
        let wheat = reference("oteryn:item.tibia.i3605").ok_or("wheat reference")?;
        let quantity = |inventory: &oteryn_protocol_oteryn::item_view::CharacterInventory| {
            inventory
                .entries
                .iter()
                .filter(|entry| entry.item_definition_ref == wheat)
                .map(|entry| entry.count.get())
                .sum::<u32>()
        };
        assert_eq!(quantity(&inventory), 0);
        let appearance =
            |map: &oteryn_protocol_oteryn::world_map::WorldMapViewSnapshot, id, revision| {
                use oteryn_protocol_oteryn::world_map::MapOrigin;
                map.tiles.iter().any(|tile| {
                    tile.position.x == 7
                        && tile.position.y == 0
                        && tile.position.floor == 7
                        && tile.items.iter().any(|entry| {
                            entry.appearance_id == id
                                && entry.origin
                                    == MapOrigin::BaseOrdinal {
                                        ordinal: 1,
                                        object_revision: revision,
                                    }
                        })
                })
            };
        assert!(appearance(&map, 3653, 0));
        if !lose_ack {
            let ordinal = session.next_command_id();
            let response = send_framed_response(&mut session, &command(FOOD)?, false).await?;
            assert_eq!(
                response,
                Response::Feedback("Use with: nothing to use here".into())
            );
            assert_eq!(session.next_command_id(), ordinal + 1);
            assert_eq!(session.inventory(), Some(&inventory));
            assert_eq!(session.world_map_snapshot().as_ref(), Some(&map));
        }
        let harvest = command(SCYTHE)?;
        let Action::UseOn(handle) = harvest.action else {
            return Err("native harvest requires a carried tool handle".into());
        };
        let payload = oteryn_dev_client::client_runtime::world_interaction::use_with_payload(
            handle,
            &harvest.target,
        )?;
        let sequence = session.last_server_sequence();
        let ordinal = session.next_command_id();
        let response = send_framed_response(&mut session, &harvest, false).await;
        if lose_ack {
            assert!(
                response.is_err(),
                "a lost commit ACK must not generate a terminal reply"
            );
        } else {
            assert_eq!(response?, Response::Feedback("Use with: completed".into()));
            assert_eq!(session.next_command_id(), ordinal + 1);
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    let inventory = session.inventory().ok_or("post-harvest inventory")?;
                    let map = session
                        .world_map_snapshot()
                        .ok_or("post-harvest tile state")?;
                    if quantity(inventory) == 1 && appearance(&map, 3651, 1) {
                        return Ok::<_, Box<dyn std::error::Error>>(());
                    }
                    session.service_liveness(Duration::from_millis(20)).await?;
                }
            })
            .await??;
        }
        Ok::<_, Box<dyn std::error::Error>>((payload, sequence))
    };
    let (retained, (payload, sequence)) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(serving, driving)
    })
    .await??;
    Ok((retained, payload, sequence))
}

#[test]
fn m08_lost_harvest_ack_replays_once_and_fences_the_old_connection() -> TestResult {
    run_case(
        "m08_lost_harvest_ack_replays_once_and_fences_the_old_connection",
        6,
        3653,
        Setup::LostHarvestAck,
        &[],
    )
}

async fn native_map_rotation(
    session: &mut oteryn_dev_client::native_session::Session<tokio::io::DuplexStream>,
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    reference: impl Fn(&str) -> Option<std::num::NonZeroU32>,
) -> TestResult<(Vec<u8>, u64)> {
    use oteryn_dev_client::{SessionEvent, client_runtime::raw_feature::CommandStatus};
    use oteryn_protocol_oteryn::world_map::{MapDefinition, MapItem, MapOrigin};
    use std::time::Duration;

    let map = owner.bundle_map().ok_or("I09 real compiled bundle")?;
    let snapshot = session.world_map_snapshot().ok_or("I09 initial domain 17")?;
    let tile = snapshot.tiles.iter().find(|tile| {
        tile.position.x == 7 && tile.position.y == 0 && tile.position.floor == 7
    }).ok_or("I09 initial chair tile")?;
    let position = tile.position;
    let before = reference("oteryn:item.tibia.i2358").ok_or("I09 original definition")?;
    let after = reference("oteryn:item.tibia.i2359").ok_or("I09 successor definition")?;
    let original = tile.items.iter().find(|item| item.appearance_id == 2358)
        .ok_or("I09 initial chair")?.clone();
    assert_eq!(original.definition, MapDefinition::Item(before));
    let MapOrigin::BaseOrdinal { ordinal, object_revision: 0 } = original.origin else {
        return Err("I09 initial chair must be a base object at revision 0".into());
    };
    let local = crate::map::overlay::TilePos { x: 7, y: 0, floor: -7 };
    let key = crate::map::view::placement_key(local, ordinal).ok_or("I09 chair placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::WorldObject(WorldObjectTarget {
            placement: placement.clone(),
            expected_revision: 0,
        }),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    }).map_err(debug)?;
    let _ = session.take_events();
    let reply = session.world_context_use(&payload).await?;
    assert_eq!(reply.status, CommandStatus::Accepted, "I09 wire reply {reply:?}");
    assert_eq!(
        oteryn_protocol_oteryn::world_object::decode_use_result(&reply.payload),
        Ok(UseDisposition::Committed),
        "I09 wire reply {reply:?}"
    );

    let persisted = sqlx::query_as::<_, (i64, i64)>(
        "SELECT object_revision, state_item_id FROM game_terrain_tool_transforms
         WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid
           AND placement=$3 AND reset_epoch=0",
    )
    .bind(id(42).as_slice())
    .bind(id(43).as_slice())
    .bind(placement.as_slice())
    .fetch_all(&harness.pool)
    .await?;
    assert_eq!(persisted, vec![(1, 2359)], "I09 durable projection row");

    let facts = map.facts.pinned();
    assert_eq!(facts.object_revision(key), 1, "I09 live map revision");
    let live_tile = crate::map::view::compose_tile(&map.overlay, &facts, local)
        .map_err(debug)?.ok_or("I09 live map tile")?;
    assert!(
        live_tile.entries.iter().any(|entry| {
            entry.source.key() == crate::map::view::MapEntryKey::Base(key)
                && entry.facts.appearance_id == 2359
                && entry.facts.definition == MapDefinition::Item(after)
        }),
        "I09 live map item did not match persisted successor"
    );
    let wanted = MapItem {
        origin: MapOrigin::BaseOrdinal { ordinal, object_revision: 1 },
        definition: MapDefinition::Item(after),
        appearance_id: 2359,
        ..original
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            for event in session.take_events() {
                if let SessionEvent::WorldMap(delta) = event
                    && delta.server_sequence > reply.server_sequence
                    && let Some(tile) = delta.value.tiles.iter().find(|tile| tile.position == position)
                {
                    if !tile.items.contains(&wanted) {
                        return Err(format!("I09 domain 17 after USE: expected {wanted:?}, got {tile:?}").into());
                    }
                    return Ok::<_, Box<dyn std::error::Error>>(());
                }
            }
            session.service_liveness(Duration::from_millis(20)).await?;
        }
    })
    .await.map_err(|_| "I09 no domain 17 tile delta after committed USE")??;
    Ok((payload, reply.server_sequence))
}

#[test]
fn i09_native_map_rotation_persists_installs_and_sends_delta() -> TestResult {
    run_case(
        "i09_native_map_rotation_persists_installs_and_sends_delta",
        6,
        2358,
        Setup::NativeMapRotation,
        &[],
    )
}

#[test]
fn m08_native_client_consumes_one_use_result_and_projects_only_the_harvest() -> TestResult {
    run_case(
        "m08_native_client_consumes_one_use_result_and_projects_only_the_harvest",
        6,
        3653,
        Setup::NativeClient,
        &[],
    )
}

async fn prove_harvest_recovery(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    admitted: super::AdmittedSession,
    intent: &UseIntent,
    reference: impl Fn(&str) -> Option<std::num::NonZeroU32>,
) -> TestResult {
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::{connection::ControlLossResult, session_ingress::UseReceipt};
    use oteryn_protocol_oteryn::world_object::{COMMAND_TYPE_USE_INTENT, decode_use_result};
    let map = owner.bundle_map().ok_or("harvest map")?;
    let first = crate::map::view::placement_key(
        crate::map::overlay::TilePos {
            x: 7,
            y: 0,
            floor: -7,
        },
        1,
    )
    .ok_or("first wheat placement")?;
    let second = crate::map::view::placement_key(
        crate::map::overlay::TilePos {
            x: 7,
            y: 1,
            floor: -7,
        },
        1,
    )
    .ok_or("second wheat placement")?;
    let (lost, payload, sequence) =
        native_client_use(owner, admitted, intent, &reference, true, None).await?;
    assert_eq!(
        map.facts.pinned().object_revision(first),
        0,
        "the committed harvest has not reached the live map"
    );
    let committed = || async {
        sqlx::query_as::<_, (i64, i64, i64, i64)>(
            "SELECT (SELECT count(*) FROM game_item_craft_records),
                    (SELECT coalesce(sum(quantity), 0)::bigint FROM game_item_instances
                     WHERE definition_production_key='oteryn:item.tibia.i3605' AND lifecycle=1),
                    (SELECT state_item_id FROM game_terrain_tool_transforms),
                    (SELECT object_revision FROM game_terrain_tool_transforms)",
        )
        .fetch_one(&harness.pool)
        .await
    };
    assert_eq!(committed().await?, (1, 1, 3651, 1));
    let command = CommandRef::new(lost.game_session_id, CommandId::new(1).map_err(debug)?);
    assert!(matches!(
        owner.states.command_ingress.pending_use_receipt(lost.game_session_id, lost.item_fence),
        Some(Some((reference, original, UseReceipt::Craft))) if reference == command && original == payload
    ));
    owner.root.await_ready().await?;
    assert_eq!(
        owner
            .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let (resumed, replay) = super::item_mutation_receipt::resume_replay_command(
        owner,
        lost,
        command,
        COMMAND_TYPE_USE_INTENT,
        &payload,
        sequence,
    )
    .await?;
    assert_eq!(
        resumed.continuity.connection_generation,
        lost.continuity.connection_generation + 1
    );
    assert_eq!(
        decode_use_result(&replay).map_err(debug)?,
        UseDisposition::Committed
    );
    assert_eq!(map.facts.pinned().object_revision(first), 1);

    // Send the old generation's fence against another valid wheat cell using the successor's
    // next ordinal. That keeps the durable replay of the first command out of the refusal path.
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&second.to_be_bytes());
    let redirected = UseIntent {
        target: UseTarget::ItemByDefinition(reference(SCYTHE).ok_or("scythe definition")?),
        use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
            placement,
            expected_revision: 0,
        })),
        ..intent.clone()
    };
    let stale_fence = lost.item_fence.ok_or("predecessor fence")?;
    let current_fence = resumed.item_fence.ok_or("successor fence")?;
    assert_ne!(
        stale_fence.connection_generation,
        current_fence.connection_generation
    );
    let actor = resumed.runtime_actor.ok_or("resumed actor")?;
    owner.root.await_ready().await?;
    let refusal = owner
        .use_craft(
            actor,
            UseCommand {
                game_session_id: resumed.game_session_id,
                command_id: resumed.continuity.next_command_id,
                item_fence: Some(stale_fence),
            },
            redirected,
            None,
            None,
        )
        .await
        .ok_or("terminal stale fence refusal")?;
    assert_eq!(refusal.disposition, UseDisposition::Rejected);
    assert_eq!(map.facts.pinned().object_revision(second), 0);
    assert_eq!(committed().await?, (1, 1, 3651, 1));
    Ok(())
}
