//! MAP-PICKUP-1 through the production command-9 dispatch, composed authority and PostgreSQL.

//! Reuses the existing fresh-session Harness, Dependencies and activated production generation.

#[test]
fn non_mint_command_9_sql_exhaustion_returns_replayable_rejection() {
    let route = include_str!("connection/routing/item_move.rs");
    let compact = route.split_whitespace().collect::<String>();
    // Only a command with no durable write may be refused; after a committed MINT the
    // retry resumes from the receipt (#3760 slice D).
    assert!(compact.contains(concat!(
        "ItemMoveStep::Deferred|ItemMoveStep::RetryPrecommitSql=>",
        "{Dispatch::Interrupted(WriteState::not_issued())}"
    )));
    assert!(compact.contains(concat!(
        "ItemMoveStep::RetryReceiptSql|ItemMoveStep::ReceiptUnavailable=>Dispatch::Interrupted(",
        "WriteState::ReceiptReadFailed(ReceiptReadFailure::Unavailable)"
    )));
    assert!(compact.contains(
        "ItemMoveStep::IssuedUnknown=>Dispatch::Interrupted(WriteState::IssuedUnknown(original))"
    ));
    let exit = include_str!("connection/serve/wake_exit.rs");
    assert!(exit.contains("WriteState::NotIssued | WriteState::ReceiptReadFailed(_) => {}"));
    assert!(exit.contains("WriteState::IssuedUnknown(pending) =>"));
    assert!(exit.contains("pending.matches(admitted.game_session_id, command)"));
    assert!(exit.contains("ServeEnd::CommandRecovery(\"command_receipt_unresolved\")"));
}

#[test]
fn non_mint_command_9_only_parks_for_holder_contention() {
    let route = include_str!("connection/routing/item_move.rs");
    // Holder contention dispatches Retry; serve/command.rs parks it (staging #3809).
    assert!(route.contains("ItemMoveStep::HolderBusy(busy) => Dispatch::Retry(busy)"));
    let serve = include_str!("connection/serve/command.rs");
    assert!(serve.contains(
        "Dispatch::Retry(busy) => {\n                    crate::gameplay_transport::park_command(busy);"
    ));
    let compact: String = route.split_whitespace().collect();
    assert!(compact.contains(concat!(
        "ItemMoveStep::Deferred|ItemMoveStep::RetryPrecommitSql|ItemMoveStep::RetryReceiptSql",
        "ifretry_item_move_until(retry_deadline).await"
    )));
    assert!(!compact.contains("ItemMoveStep::RetryPrecommitSql=>Dispatch::Retry"));
    assert!(!compact.contains("ItemMoveStep::RetryPrecommitSql|ItemMoveStep::IssuedUnknown"));
}

#[test]
fn non_mint_command_9_busy_exhaustion_parks_instead_of_disconnects() {
    let route = include_str!("connection/routing/item_move.rs");
    // Holder contention dispatches Retry; serve/command.rs parks it (staging #3809).
    assert!(route.contains("ItemMoveStep::HolderBusy(busy) => Dispatch::Retry(busy)"));
    let serve = include_str!("connection/serve/command.rs");
    assert!(serve.contains(
        "Dispatch::Retry(busy) => {\n                    crate::gameplay_transport::park_command(busy);"
    ));
    let owner = include_str!("item_move.rs");
    assert!(owner.contains("LoopMoveResult::Busy => ItemMoveStep::Result(ItemMoveOutcome::Stale"));
    assert!(owner.contains("LoopMoveResult::HolderBusy(busy) => ItemMoveStep::HolderBusy(busy)"));
}

use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async as run;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::item_mint::{
    GroundPlacement, ItemMintCause, ItemMintOutcome, ItemMintRequest,
};
use crate::durability::item_transfer::{ItemTransferDestination, ItemTransferRequest};
use crate::foundation::{ChannelRuntimeV1, CommandId, CommandRef, MovementLocalPosition};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_move::{ItemMoveStep, item_move};
use crate::gameplay_transport::item_ref_admission::{NativeItemWeights, generation_item_facts};
use crate::gameplay_transport::item_view::{ItemKey, ItemViewContinuity, SessionItemView};
use crate::gameplay_transport::world_map::{MapUpdate, SessionMapView};
use crate::map::boot::{BootPins, boot, tests as bundle_fixture};
use crate::map::facts::ItemDefinition;
use oteryn_protocol_oteryn::item_view::{
    ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, ItemMoveSelection, WorldTilePosition,
    encode_item_move_intent_for,
};

const SELECTION: ItemMoveSelection = ItemMoveSelection {
    equip_drop: true,
    container_tree: true,
    world_interaction: true,
    manual_sort: false,
};

const LONG_CHAIN_END: u16 = 208;

#[test]
fn map_pickup_dispatch_mints_moves_rehides_resends_and_replays_after_a_crash() -> TestResult {
    scenario(true, false, 0, None)
}

#[test]
fn m06_holder_fifo_map_pickup_after_mint_queues_when_holder_is_busy() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario_after_mint(AfterMint::BusyHolder, false, 0, None)
}

// #3760 slice D: once the MINT committed, a failed Ground read on the resend is a receipt
// retry, never the precommit rejection; the next resend replays without a second MINT.
#[test]
fn committed_map_mint_with_unavailable_ground_retries_receipt_not_rejection() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario_after_mint(AfterMint::UnavailableGround, false, 0, None)
}

#[path = "postgres_tests/loop_map_pickup/refused_checkout.rs"]
mod refused_checkout;

#[test]
fn refused_map_mint_checkout_keeps_the_write_absent_and_parks() -> TestResult {
    scenario_after_mint(AfterMint::RefusedCheckout, false, 0, None)
}

#[test]
fn m06_holder_fifo_uncertain_mint_keeps_origin_and_retries_receipt() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario_after_mint(AfterMint::BusyReceipt, false, 0, None)
}

#[test]
fn map_pickup_dispatch_refusals_write_nothing_and_preserve_the_handle() -> TestResult {
    scenario(false, true, 0, None)
}

#[test]
fn map_pickup_dispatch_to_main_backpack_resends_its_tile() -> TestResult {
    scenario(false, false, 0, None)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Teleport {
    Chain,
    Full,
    FullEntry,
    Cycle,
    LongCycleCarried,
    LongCycleAuthored,
    LongChain,
    RollbackGround,
    RollbackPortal,
    InterleavedCarried,
    InterleavedAuthored,
    InterleavedPlain,
    UnavailableGround,
    UnavailablePortal,
    StaleLanding,
    Blocked,
}

#[test]
fn item_teleport_chain_commits_and_replays() -> TestResult {
    scenario(false, false, 0, Some(Teleport::Chain))
}

#[test]
fn item_teleport_full_landing_keeps_the_entry() -> TestResult {
    scenario(false, false, 0, Some(Teleport::Full))
}

#[test]
fn item_teleport_blocked_landing_writes_nothing() -> TestResult {
    scenario(false, false, 0, Some(Teleport::Blocked))
}

#[test]
fn item_teleport_full_entry_preserves_the_map_source() -> TestResult {
    scenario(false, false, 0, Some(Teleport::FullEntry))
}

#[test]
fn item_teleport_cycle_keeps_the_entry() -> TestResult {
    scenario(false, false, 0, Some(Teleport::Cycle))
}

#[test]
fn item_teleport_long_cycle_keeps_carried_item_at_entry() -> TestResult {
    scenario(false, false, 0, Some(Teleport::LongCycleCarried))
}

#[test]
fn item_teleport_long_cycle_keeps_authored_item_at_entry() -> TestResult {
    scenario(false, false, 0, Some(Teleport::LongCycleAuthored))
}

#[test]
fn item_teleport_long_chain_moves_carried_and_authored_items_to_the_end() -> TestResult {
    scenario(false, false, 0, Some(Teleport::LongChain))
}

#[test]
fn item_teleport_commit_rollback_restores_authored_item_at_plain_destination() -> TestResult {
    scenario(false, false, 0, Some(Teleport::RollbackGround))
}

#[test]
fn item_teleport_commit_rollback_restores_authored_item_at_portal_destination() -> TestResult {
    scenario(false, false, 0, Some(Teleport::RollbackPortal))
}

#[test]
fn item_teleport_carried_drop_rechecks_the_actor_after_staging() -> TestResult {
    scenario(false, false, 0, Some(Teleport::InterleavedCarried))
}

#[test]
fn item_teleport_authored_drop_rechecks_the_actor_after_staging() -> TestResult {
    scenario(false, false, 0, Some(Teleport::InterleavedAuthored))
}

#[test]
fn item_teleport_plain_authored_drop_rechecks_the_actor_after_staging() -> TestResult {
    scenario(false, false, 0, Some(Teleport::InterleavedPlain))
}

#[test]
fn item_teleport_busy_drop_restores_authored_item_at_plain_destination() -> TestResult {
    scenario(false, false, 0, Some(Teleport::UnavailableGround))
}

#[test]
fn item_teleport_busy_drop_restores_authored_item_at_portal_destination() -> TestResult {
    scenario(false, false, 0, Some(Teleport::UnavailablePortal))
}

#[test]
fn item_teleport_unreconciled_landing_refuses_the_move() -> TestResult {
    scenario(false, false, 0, Some(Teleport::StaleLanding))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AfterMint {
    Continue,
    /// The move receipt fails after MINT, as at a process boundary.
    Crash,
    /// The holder is checked out between MINT and the Ground reread.
    BusyHolder,
    BusyReceipt,
    RefusedCheckout,
    /// As `Crash`, then the resend's first Ground read fails without holder contention.
    UnavailableGround,
}

fn scenario(crash: bool, full: bool, epoch: u64, teleport: Option<Teleport>) -> TestResult {
    let after_mint = if crash {
        AfterMint::Crash
    } else {
        AfterMint::Continue
    };
    scenario_after_mint(after_mint, full, epoch, teleport)
}

fn scenario_after_mint(
    after_mint: AfterMint,
    full: bool,
    epoch: u64,
    teleport: Option<Teleport>,
) -> TestResult {
    let crash = matches!(after_mint, AfterMint::Crash | AfterMint::UnavailableGround);
    // These three full database bootstraps share the test cluster. Serialize this fixture's
    // setup/teardown so concurrent migrations cannot exhaust the owner's fixed DB deadlines.
    static DATABASE_BOOT: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _database_boot = DATABASE_BOOT
        .lock()
        .map_err(|_| "map pickup test gate poisoned")?;
    run(async move |admin| {
        // Boot loads this catalogue; here the first carried drop would parse it inside its held pass.
        oteryn_gameplay_quests::quest::reward_callbacks::embedded_callbacks()?;
        let harness =
            Harness::create_with_admission_seed(admin, "map_pickup_dispatch", true, false).await?;
        if epoch != 0 {
            let database: String = sqlx::query_scalar("SELECT current_database()")
                .fetch_one(&harness.pool)
                .await?;
            eprintln!("WORLD-RESET-MAP-PG: {database}, epoch={epoch}, full={full}");
        }
        super::reset();
        let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        assert_eq!(harness.root.active_world_reset_epoch(world_id).await?, None);
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, activated_pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("item index")?;
        let backpack_definition = crate::gameplay_transport::item_look::typed_definition(
            index,
            index
                .definition_ref("Item", "oteryn:item.tibia.i2854", "definition-r1")
                .ok_or("backpack ref")?,
        )
        .ok_or("backpack definition")?;
        let coin_definition = crate::gameplay_transport::item_look::typed_definition(
            index,
            index
                .definition_ref("Item", "oteryn:item.tibia.i3031", "definition-r1")
                .ok_or("coin ref")?,
        )
        .ok_or("coin definition")?;
        let backpack_facts = generation_item_facts(native, &backpack_definition).map_err(debug)?;
        let box_id = index
            .definition_ref(
                "Item",
                &backpack_definition.production_key,
                &backpack_definition.revision_ref,
            )
            .ok_or("box id")?
            .get()
            - 1;
        let coin_id = index
            .definition_ref(
                "Item",
                &coin_definition.production_key,
                &coin_definition.revision_ref,
            )
            .ok_or("coin id")?
            .get()
            - 1;
        let (mut bytes, mut bundle_pins) = bundle_fixture::bundle_with_item_ids(
            (&backpack_definition.production_key, box_id),
            (&coin_definition.production_key, coin_id),
        );
        if teleport.is_some() {
            let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
            bundle.manifest.palette[0].key = "oteryn:terrain.tibia.i100".into();
            let portal = "oteryn:item.tibia.i37001";
            let palette = u32::try_from(bundle.manifest.palette.len())?;
            bundle
                .manifest
                .palette
                .push(oteryn_world_bundle::writer::PaletteEntry {
                    key: portal.into(),
                    family: oteryn_world_bundle::writer::Family::Item,
                    id: index
                        .definition_ref("Item", portal, "definition-r1")
                        .ok_or("portal ref")?
                        .get()
                        - 1,
                    terrain: None,
                });
            let tiles = &mut bundle.sectors[0].tiles;
            let mut plain = tiles
                .iter()
                .find(|tile| tile.x == 7)
                .ok_or("grass tile")?
                .clone();
            plain.items.truncate(1);
            tiles.retain(|tile| tile.x != 6);
            let last_hop = (teleport == Some(Teleport::Cycle)).then_some(8);
            let portals = match teleport {
                Some(Teleport::LongCycleCarried | Teleport::LongCycleAuthored) => (8..=24)
                    .map(|x| (x, Some(if x == 24 { 8 } else { x + 1 })))
                    .collect(),
                Some(Teleport::LongChain) => {
                    bundle.manifest.world.max_x = LONG_CHAIN_END + 1;
                    (8..=LONG_CHAIN_END)
                        .map(|x| (x, (x < LONG_CHAIN_END).then_some(x + 1)))
                        .collect()
                }
                Some(
                    Teleport::UnavailableGround
                    | Teleport::RollbackGround
                    | Teleport::InterleavedPlain,
                ) => vec![(8, None)],
                _ => vec![(6, Some(11)), (8, Some(9)), (9, Some(10)), (10, last_hop)],
            };
            for (x, to) in portals {
                let mut tile = plain.clone();
                tile.x = x;
                if let Some(to) = to {
                    tile.items.push(oteryn_world_bundle::sector::Item {
                        palette,
                        depth: 0,
                        attrs: oteryn_world_bundle::sector::Attrs {
                            teleport: Some((to, 0, (-7_i8).to_ne_bytes()[0])),
                            ..Default::default()
                        },
                    });
                }
                tiles.push(tile);
            }
            tiles.sort_by_key(|tile| (tile.y, tile.x));
            if teleport == Some(Teleport::LongChain) {
                use oteryn_world_bundle::{bundle::Sector, sector::SECTOR_SIZE};
                let sector_x = |x| x / SECTOR_SIZE;
                bundle.sectors = tiles
                    .chunk_by(|a, b| sector_x(a.x) == sector_x(b.x))
                    .map(|tiles| Sector {
                        floor: -7,
                        sx: sector_x(tiles[0].x),
                        sy: 0,
                        tiles: tiles.to_vec(),
                    })
                    .collect();
            }
            bytes = oteryn_world_bundle::writer::write(
                &bundle.manifest,
                &bundle.sectors,
                &bundle.spawns,
            )
            .map_err(debug)?;
            bundle_pins.digest = oteryn_world_bundle::bundle::read(&bytes)
                .map_err(debug)?
                .digest;
        }
        let base = crate::map::load(&bytes, &bundle_pins).map_err(debug)?;
        let world = boot(
            &bytes,
            &BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: bundle_pins,
                start: crate::map::overlay::TilePos {
                    x: 7,
                    y: 0,
                    floor: -7,
                },
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| {
                Some(ItemDefinition {
                    reference: index.definition_ref("Item", key, "definition-r1")?,
                    solid: Some(key == backpack_definition.production_key),
                    blocks_projectile: false,
                    pickupable: key == coin_definition.production_key,
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        if teleport == Some(Teleport::Cycle) {
            use crate::content::LogicalCell;
            for (x, target) in [(8, 9), (9, 10), (10, 8)] {
                let from = LogicalCell { x, y: 0, z: 7 };
                assert_eq!(
                    crate::map::floor::resolve_teleport_arrival(&cells, from).map_err(debug)?,
                    LogicalCell { x: target, ..from },
                );
            }
        }
        if epoch != 0 {
            // An already activated pointer models boot after step 4. This is
            // map-consumer qualification, not evidence for the activation writer.
            sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,$7,$4,$5,$6,'TIBIA_SERVER_SAVE_BERLIN_06',1,statement_timestamp(),to_char(game_server_save_day(statement_timestamp()),'YYYY-MM'))")
                .bind(world_id.as_bytes().as_slice()).bind(epoch.to_string()).bind(world.base().digest().as_slice()).bind(generation.identity().server_artifact_digest().as_slice()).bind(generation.identity().client_artifact_digest().as_slice()).bind(activated_pin.frame_binding().digest().as_slice()).bind(crate::map::overlay::map_revision(world.base())).execute(&harness.pool).await?;
            sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,$2::text::numeric)")
                .bind(world_id.as_bytes().as_slice()).bind(epoch.to_string()).execute(&harness.pool).await?;
        }
        let boot_epoch = harness
            .root
            .active_world_reset_epoch(world_id)
            .await?
            .unwrap_or(0);
        assert_eq!(boot_epoch, epoch);
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            activated_pin.frame_binding().digest(),
            world.map_revision_digest(),
            (7, 0, 7),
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
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 7,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&harness, &authority);
        let drain =
            crate::gameplay_transport::gameplay_drain::GameplayDrain::at_reset_epoch(boot_epoch);
        owner.reset_epoch = drain.epoch();
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        let session = deps.admitted.game_session_id;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(session)
        .await?
        .0;
        // Production first entry binds the admitted lease to the player slot
        // (composed_admission/first_entry.rs); the item-move recheck requires it.
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
        let command_ref = |n| -> TestResult<CommandRef> {
            Ok(CommandRef::new(session, CommandId::new(n).map_err(debug)?))
        };
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice()).bind(activated_pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        // Seed only the carried target, using the existing MINT/TRANSFER owners. The behavior
        // under test starts below at the real dispatch, with a map handle issued by domain 17.
        let mut carried = None;
        for ordinal in 0..=(if full { 20 } else { 1 }) {
            let mut seed = harness
                .root
                .freeze_item_mint(
                    &authority,
                    &harness.node,
                    ItemMintRequest {
                        cause: ItemMintCause::for_test(
                            deps.admitted.world_id,
                            deps.admitted.channel_id,
                            fence.scope_ownership_generation,
                            ordinal + 1,
                            1,
                            crate::durability::item_mint::TypedDefinitionRef {
                                family: "LootTable".into(),
                                production_key: "fixture:loot.map-target".into(),
                                revision_ref: "definition-r1".into(),
                            },
                            "fixture:purpose.map-target".into(),
                            0,
                        ),
                        item: backpack_definition.clone(),
                        quantity: 1,
                        ground: GroundPlacement {
                            spatial_position:
                                crate::durability::map_item_mint_audit::map_item_spatial_position(
                                    7, 0, -7,
                                ),
                            corpse_ref: id(3).to_vec(),
                            map_revision: world.map_revision().into(),
                            content_revision: "content-1".into(),
                            native_room_placement_context: world.base().digest().to_vec(),
                        },
                        content_revision: "content-1".into(),
                        ruleset_revision: "ruleset-1".into(),
                        sim_revision: "sim-1".into(),
                    },
                )
                .await
                .map_err(debug)?;
            let permit = owner.optional_spell_lane_permit().await.ok_or("lane")?;
            let backpack = match harness
                .root
                .commit_item_mint(&permit, &authority, &harness.node, &mut seed)
                .await
                .map_err(debug)?
            {
                ItemMintOutcome::Committed(item) => item.item_instance_id,
                other => return Err(debug(other)),
            };
            let mut transfer = harness
                .root
                .freeze_item_transfer(
                    &authority,
                    &harness.node,
                    fence,
                    ItemTransferRequest {
                        weight_generation_digest: native.source_digest(),
                        command: command_ref(100 + u64::from(ordinal))?,
                        source_item_instance_id: backpack,
                        destination: if ordinal == 0 {
                            ItemTransferDestination::ContainerSlot
                        } else {
                            ItemTransferDestination::MainBackpack
                        },
                        item: backpack_facts.clone(),
                        backpack: (ordinal != 0).then(|| backpack_facts.clone()),
                        content_revision: "content-1".into(),
                        ruleset_revision: "ruleset-1".into(),
                        sim_revision: "sim-1".into(),
                    },
                    &NativeItemWeights(native),
                )
                .await
                .map_err(debug)?;
            harness
                .root
                .commit_item_transfer(
                    &permit,
                    &authority,
                    &harness.node,
                    fence,
                    &mut transfer,
                    &NativeItemWeights(native),
                )
                .await
                .map_err(debug)?;
            drop(permit);
            if ordinal == 1 {
                carried = Some(backpack);
            }
        }
        let mut items = SessionItemView::resume(ItemViewContinuity::default())
            .with_equip_drop()
            .with_container_tree()
            .with_map_view();
        items
            .snapshot(
                owner
                    .observe_character_inventory(deps.actor, session)
                    .await
                    .ok_or("inventory")?,
                None,
            )
            .map_err(debug)?;
        let mut map = SessionMapView::default();
        let Some(MapUpdate::Snapshot(snapshot)) = owner
            .observe_world_map(deps.actor, &mut map, &mut items)
            .await
            .ok_or("map")?
            .map_err(debug)?
        else {
            return Err("map snapshot".into());
        };
        let snapshot =
            oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(&snapshot.payload)
                .map_err(debug)?;
        assert_eq!(snapshot.header.reset_epoch, epoch);
        let key = ItemKey::MapBase {
            bundle_digest: world.base().digest(),
            placement_key: crate::map::view::placement_key(
                crate::map::overlay::TilePos {
                    x: 7,
                    y: 0,
                    floor: -7,
                },
                1,
            )
            .ok_or("key")?,
            reset_epoch: epoch,
        };
        if let Some(teleport) = teleport {
            use crate::durability::map_item_mint_audit::map_item_spatial_position as cell;
            if matches!(
                teleport,
                Teleport::Full | Teleport::FullEntry | Teleport::StaleLanding
            ) {
                let cell_x = if teleport == Teleport::FullEntry {
                    8
                } else {
                    9
                };
                let stale = teleport == Teleport::StaleLanding;
                let roots = if stale {
                    1
                } else {
                    crate::durability::ground_cell_limit::GROUND_CELL_ROOT_LIMIT
                };
                let generation = if stale { 2_i32 } else { 1 };
                let revision = format!(
                    "sha256:{}",
                    native
                        .source_digest()
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>()
                );
                let mut tx = harness.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role = replica")
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("WITH roots AS (
                    INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
                    SELECT game_character_uuid_v7(),encode($1,'hex')::uuid,'Item',$2,'definition-r1',1,1,game_character_uuid_v7()
                    FROM generate_series(1,$3) RETURNING item_instance_id,world_id
                ) INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,content_revision,native_room_placement_context,stack_ordinal)
                  SELECT item_instance_id,world_id,encode($4,'hex')::uuid,$9,$5,convert_to('fixture','UTF8'),$6,$7,$8,nextval('game_item_ground_stack_ordinal_seq') FROM roots")
                    .bind(id(42).as_slice()).bind(&coin_definition.production_key)
                    .bind(i32::try_from(roots)?)
                    .bind(id(43).as_slice()).bind(cell(cell_x,0,-7)).bind(world.map_revision())
                    .bind(revision).bind(activated_pin.frame_binding().digest().as_slice())
                    .bind(generation).execute(&mut *tx).await?;
                tx.commit().await?;
            }
            let before = footprint(&harness.pool).await?;
            eprintln!("POSTGRES_DATABASE_READY item_teleport");
            for (command_id, source) in [
                (20, ItemKey::Instance(carried.ok_or("carried bag")?)),
                (21, key),
            ] {
                match teleport {
                    Teleport::LongCycleCarried | Teleport::InterleavedCarried if source == key => {
                        continue;
                    }
                    Teleport::FullEntry
                    | Teleport::LongCycleAuthored
                    | Teleport::UnavailableGround
                    | Teleport::UnavailablePortal
                    | Teleport::RollbackGround
                    | Teleport::RollbackPortal
                    | Teleport::InterleavedAuthored
                    | Teleport::InterleavedPlain
                        if source != key =>
                    {
                        continue;
                    }
                    _ => {}
                }
                let command = UseCommand {
                    game_session_id: session,
                    command_id,
                    item_fence: Some(fence),
                };
                let x = if teleport == Teleport::Blocked { 6 } else { 8 };
                let handle = items.table().handle(&source).ok_or("source handle")?;
                let drop_payload = |handle| {
                    encode_item_move_intent_for(
                        &ItemMoveIntent {
                            source: handle,
                            destination: ItemMoveDestination::Ground(WorldTilePosition {
                                x,
                                y: 0,
                                floor: 7,
                            }),
                        },
                        SELECTION,
                    )
                    .map_err(debug)
                };
                let mut payload = drop_payload(handle)?;
                if matches!(
                    teleport,
                    Teleport::InterleavedCarried
                        | Teleport::InterleavedAuthored
                        | Teleport::InterleavedPlain
                ) {
                    assert_eq!(
                        lose_control_while_staging_drop(
                            &harness, &owner, deps.actor, command, &payload, &mut items,
                        )
                        .await?,
                        ItemMoveStep::Result(ItemMoveOutcome::Stale, vec![]),
                    );
                    let after = footprint(&harness.pool).await?;
                    assert_eq!(after[0], before[0]);
                    assert_eq!(after[3..], before[3..]);
                    assert_eq!(items.resolve(handle), Some(source));
                    break;
                }
                let rollback = matches!(
                    teleport,
                    Teleport::RollbackGround | Teleport::RollbackPortal
                );
                let busy = matches!(
                    teleport,
                    Teleport::UnavailableGround | Teleport::UnavailablePortal
                );
                let retry = busy || rollback;
                if retry {
                    if busy {
                        refuse_ground_drop_checkout(
                            &harness, &owner, deps.actor, command, &payload, &mut items,
                        )
                        .await?;
                    } else {
                        rollback_ground_drop_at_commit(
                            &harness, &owner, deps.actor, command, &payload, &mut items,
                        )
                        .await?;
                    }
                    let after = footprint(&harness.pool).await?;
                    assert_eq!(after[0], before[0]);
                    // A refused holder charges nothing; a write that rolled back does.
                    assert_eq!(
                        after[1..3],
                        [before[1] + 1, before[2] + i64::from(rollback)]
                    );
                    assert_eq!(after[3..], before[3..]);

                    // A fresh projection and a different command must be able to take the source.
                    let mut refreshed_map = SessionMapView::default();
                    let mut refreshed_items =
                        SessionItemView::resume(ItemViewContinuity::default())
                            .with_equip_drop()
                            .with_container_tree()
                            .with_map_view();
                    owner
                        .observe_world_map(deps.actor, &mut refreshed_map, &mut refreshed_items)
                        .await
                        .ok_or("map after recovery")?
                        .map_err(debug)?;
                    let refreshed_handle = refreshed_items
                        .table()
                        .handle(&key)
                        .ok_or("authored source still hidden after rollback")?;
                    payload = drop_payload(refreshed_handle)?;
                    items = refreshed_items;
                }
                let command = UseCommand {
                    command_id: command_id + u64::from(retry),
                    ..command
                };
                let mut replay = SessionItemView::resume(ItemViewContinuity::default());
                for view in [&mut items, &mut replay] {
                    super::maintain_ready(owner.root).await?;
                    let result = item_move(
                        &owner, deps.actor, command, &payload, SELECTION, false, view,
                    )
                    .await;
                    if matches!(teleport, Teleport::FullEntry | Teleport::StaleLanding) {
                        let outcome = if teleport == Teleport::FullEntry {
                            ItemMoveOutcome::NoRoom
                        } else {
                            ItemMoveOutcome::Blocked
                        };
                        assert_eq!(result, ItemMoveStep::Result(outcome, vec![]));
                        let after = footprint(&harness.pool).await?;
                        if teleport == Teleport::StaleLanding && source == key {
                            // The reserved work is charged, but the MINT and move roll back.
                            assert_eq!(after[0], before[0]);
                            assert_eq!(after[1..3], [before[1] + 1, before[2] + 1]);
                            assert_eq!(after[3..], before[3..]);
                        } else {
                            assert_eq!(after, before);
                        }
                        assert_eq!(view.resolve(handle), Some(source));
                        break;
                    }
                    if teleport == Teleport::Blocked {
                        assert!(
                            matches!(
                                result,
                                ItemMoveStep::Result(ItemMoveOutcome::Blocked, _)
                                    | ItemMoveStep::Refused(ItemMoveOutcome::Blocked, _)
                            ),
                            "{result:?}"
                        );
                        assert_eq!(footprint(&harness.pool).await?, before);
                        break;
                    }
                    assert!(
                        matches!(result, ItemMoveStep::Result(ItemMoveOutcome::Moved, _)),
                        "{result:?}"
                    );
                    let positions: Vec<Vec<u8>> = sqlx::query_scalar(
                        "SELECT g.spatial_position FROM game_item_loop_move_receipts r
                         JOIN game_item_loop_move_lines l USING(transaction_id)
                         JOIN game_item_ground_locations g USING(item_instance_id)
                         WHERE r.command_id=$1::bigint AND l.to_spatial_position=g.spatial_position",
                    ).bind(i64::try_from(command.command_id)?).fetch_all(&harness.pool).await?;
                    assert_eq!(
                        positions,
                        [cell(
                            if matches!(
                                teleport,
                                Teleport::Full
                                    | Teleport::Cycle
                                    | Teleport::LongCycleCarried
                                    | Teleport::LongCycleAuthored
                                    | Teleport::UnavailableGround
                                    | Teleport::RollbackGround
                            ) {
                                8
                            } else if teleport == Teleport::LongChain {
                                LONG_CHAIN_END
                            } else {
                                10
                            },
                            0,
                            -7
                        )]
                    );
                }
            }
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        let handle = items.table().handle(&key).ok_or("map handle")?;
        if epoch != 0 {
            assert!(matches!(
                crate::gameplay_transport::item_look::look_item(
                    &owner,
                    deps.actor,
                    session,
                    Some(fence),
                    &items,
                    handle,
                )
                .await
                .result,
                oteryn_protocol_oteryn::item_look::ItemLookResult::Text(_)
            ));
        }
        let payload = encode_item_move_intent_for(
            &ItemMoveIntent {
                source: handle,
                destination: if crash {
                    ItemMoveDestination::Container(
                        items
                            .table()
                            .handle(&ItemKey::Instance(carried.ok_or("carried bag")?))
                            .ok_or("carried handle")?,
                        None,
                    )
                } else {
                    ItemMoveDestination::MainBackpack
                },
            },
            SELECTION,
        )
        .map_err(debug)?;
        let command = UseCommand {
            game_session_id: session,
            command_id: 20,
            item_fence: Some(fence),
        };
        let before = footprint(&harness.pool).await?;
        if full {
            // A full real backpack refuses before MINT; reach and stale identities likewise
            // preserve both the durable footprint and the issued source handle.
            for (x, assert_far) in [(1, true), (7, false)] {
                let mut runtime = owner.runtime.lock().await;
                let mut movement = runtime.borrow_movement_position();
                loop {
                    let snapshot = movement.read(deps.actor).map_err(debug)?;
                    let at = snapshot.position();
                    if at.x == x {
                        break;
                    }
                    movement
                        .commit_cardinal(
                            snapshot,
                            MovementLocalPosition {
                                x: at.x + (x - at.x).signum(),
                                ..at
                            },
                        )
                        .map_err(debug)?;
                }
                drop(runtime);
                if assert_far {
                    assert_eq!(
                        item_move(
                            &owner, deps.actor, command, &payload, SELECTION, false, &mut items
                        )
                        .await,
                        ItemMoveStep::Result(ItemMoveOutcome::TooFar, vec![])
                    );
                    assert_eq!(footprint(&harness.pool).await?, before);
                    assert_eq!(items.resolve(handle), Some(key));
                }
            }
            assert_eq!(
                item_move(
                    &owner, deps.actor, command, &payload, SELECTION, false, &mut items
                )
                .await,
                ItemMoveStep::Result(ItemMoveOutcome::NoRoom, vec![])
            );
            assert_eq!(footprint(&harness.pool).await?, before);
            assert_eq!(items.resolve(handle), Some(key));
            for stale in [
                ItemKey::MapBase {
                    bundle_digest: [9; 32],
                    placement_key: match key {
                        ItemKey::MapBase { placement_key, .. } => placement_key,
                        _ => return Err("key".into()),
                    },
                    reset_epoch: epoch,
                },
                ItemKey::MapBase {
                    bundle_digest: world.base().digest(),
                    placement_key: match key {
                        ItemKey::MapBase { placement_key, .. } => placement_key,
                        _ => return Err("key".into()),
                    },
                    reset_epoch: epoch + 1,
                },
            ] {
                items.map_view(&[stale], |_| Ok(())).map_err(debug)?;
                let handle = items.table().handle(&stale).ok_or("stale handle")?;
                let payload = encode_item_move_intent_for(
                    &ItemMoveIntent {
                        source: handle,
                        destination: ItemMoveDestination::MainBackpack,
                    },
                    SELECTION,
                )
                .map_err(debug)?;
                assert_eq!(
                    item_move(
                        &owner, deps.actor, command, &payload, SELECTION, false, &mut items
                    )
                    .await,
                    ItemMoveStep::Result(ItemMoveOutcome::Stale, vec![])
                );
                assert_eq!(footprint(&harness.pool).await?, before);
                if epoch != 0 {
                    assert_eq!(
                        crate::gameplay_transport::item_look::look_item(
                            &owner,
                            deps.actor,
                            session,
                            Some(fence),
                            &items,
                            handle,
                        )
                        .await
                        .result,
                        oteryn_protocol_oteryn::item_look::ItemLookResult::Refused(
                            oteryn_protocol_oteryn::item_look::ItemLookRefusal::NotAvailable
                        )
                    );
                }
                assert_eq!(items.resolve(handle), Some(stale));
            }
        } else {
            if crash {
                // Inject the process boundary after MINT by refusing the subsequent move receipt.
                sqlx::raw_sql("CREATE FUNCTION test_map_pickup_crash() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'map pickup crash boundary'; END $$; CREATE TRIGGER test_map_pickup_crash BEFORE INSERT ON game_item_loop_move_receipts FOR EACH ROW EXECUTE FUNCTION test_map_pickup_crash()")
                .execute(&harness.pool).await?;
                assert_eq!(
                    item_move(
                        &owner, deps.actor, command, &payload, SELECTION, false, &mut items
                    )
                    .await,
                    ItemMoveStep::IssuedUnknown
                );
                assert_eq!(mint_and_move_counts(&harness.pool).await?, (1, 0, 1));
                // Rebuild the cache, just as after process loss: the base stays hidden and the one
                // minted instance is on Ground. Retain the request's session handle for its resend.
                std::sync::Arc::get_mut(&mut owner.states)
                    .expect("W02: isolated fixture state")
                    .loop_ground = Default::default();
                let ground = crate::gameplay_transport::loop_move::loop_ground(
                    &owner,
                    world.base(),
                    Some(index),
                )
                .await
                .ok_or("rebuilt ground")?;
                let (pos, ordinal) = crate::map::view::placement_of(match key {
                    ItemKey::MapBase { placement_key, .. } => placement_key,
                    _ => return Err("key".into()),
                })
                .ok_or("placement")?;
                assert!(
                    ground
                        .overlay()
                        .tile(pos)
                        .ok_or("hidden tile")?
                        .is_hidden(ordinal)
                );
                sqlx::raw_sql("DROP TRIGGER test_map_pickup_crash ON game_item_loop_move_receipts; DROP FUNCTION test_map_pickup_crash()") .execute(&harness.pool).await?;
            }
            if after_mint == AfterMint::UnavailableGround {
                // The receipt checkout finds the committed MINT; the Ground read after it
                // fails without holder contention (a table only that read joins is locked
                // until the pass ends), so the loop owner returns Retry inside the lane.
                std::sync::Arc::get_mut(&mut owner.states)
                    .ok_or("isolated fixture state")?
                    .loop_ground = Default::default();
                use crate::gameplay_transport::loop_move::map_pickup::AFTER_MAP_MINT;
                use std::sync::Arc;
                use tokio::sync::Notify;

                let barrier = Arc::new((Notify::new(), Notify::new()));
                use crate::gameplay_transport::{
                    PendingCommand, WriteState, with_command_identity, with_command_write,
                };
                let original = PendingCommand::from_wire(
                    session,
                    oteryn_protocol_oteryn::ClientCommandView {
                        command_id: command.command_id,
                        command_type:
                            oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT,
                        payload: &payload,
                    },
                )
                .ok_or("pickup identity")?;
                let retry = with_command_identity(
                    original,
                    with_command_write(
                        WriteState::not_issued(),
                        AFTER_MAP_MINT.scope(
                            std::cell::RefCell::new(Some(Arc::clone(&barrier))),
                            item_move(
                                &owner, deps.actor, command, &payload, SELECTION, false, &mut items,
                            ),
                        ),
                    ),
                );
                tokio::pin!(retry);
                tokio::select! {
                    result = &mut retry => return Err(format!(
                        "pickup ended before its committed MINT was observed: {result:?}"
                    ).into()),
                    () = barrier.0.notified() => {}
                }
                let mut lock = harness.pool.begin().await?;
                sqlx::raw_sql(
                    "LOCK TABLE game_elemental_energy_field_receipts IN ACCESS EXCLUSIVE MODE",
                )
                .execute(&mut *lock)
                .await?;
                barrier.1.notify_one();
                let (step, write) = retry.await;
                lock.rollback().await?;
                assert_eq!(
                    step,
                    ItemMoveStep::RetryReceiptSql,
                    "a committed MINT must not be refused as a precommit failure"
                );
                assert_eq!(write, WriteState::IssuedUnknown(original));
                assert_eq!(mint_and_move_counts(&harness.pool).await?, (1, 0, 1));
                println!("map pickup slice D: committed MINT retried from its receipt");
            }
            if after_mint == AfterMint::RefusedCheckout {
                refused_checkout::assert_parked(
                    &harness,
                    &owner,
                    &before,
                    item_move(
                        &owner, deps.actor, command, &payload, SELECTION, false, &mut items,
                    ),
                )
                .await?;
            }
            if matches!(after_mint, AfterMint::BusyHolder | AfterMint::BusyReceipt) {
                let ItemKey::MapBase { placement_key, .. } = key else {
                    return Err("expected a map placement".into());
                };
                busy_holder_after_mint(
                    &owner,
                    &harness.pool,
                    (placement_key, command),
                    after_mint,
                    item_move(
                        &owner, deps.actor, command, &payload, SELECTION, false, &mut items,
                    ),
                )
                .await?;
            }
            let step = item_move(
                &owner, deps.actor, command, &payload, SELECTION, false, &mut items,
            )
            .await;
            assert!(
                matches!(step, ItemMoveStep::Result(ItemMoveOutcome::Moved, _)),
                "pickup retry returned {step:?}"
            );
            assert_eq!(mint_and_move_counts(&harness.pool).await?, (1, 1, 0));
            let moved = footprint(&harness.pool).await?;
            assert!(matches!(
                item_move(
                    &owner, deps.actor, command, &payload, SELECTION, false, &mut items
                )
                .await,
                ItemMoveStep::Result(ItemMoveOutcome::Moved, _)
            ));
            assert_eq!(footprint(&harness.pool).await?, moved);
            let second = UseCommand {
                command_id: 21,
                ..command
            };
            assert_eq!(
                item_move(
                    &owner, deps.actor, second, &payload, SELECTION, false, &mut items
                )
                .await,
                ItemMoveStep::Result(ItemMoveOutcome::Stale, vec![])
            );
            assert_eq!(footprint(&harness.pool).await?, moved);
            let Some(MapUpdate::Delta(delta)) = owner
                .observe_world_map(deps.actor, &mut map, &mut items)
                .await
                .ok_or("resend")?
                .map_err(debug)?
            else {
                return Err("tile delta".into());
            };
            let delta = oteryn_protocol_oteryn::world_map::decode_world_map_delta(
                &snapshot.header,
                &delta.payload,
            )
            .map_err(debug)?;
            let tile = delta
                .tiles
                .iter()
                .find(|tile| {
                    tile.position.x == 7 && tile.position.y == 0 && tile.position.floor == 7
                })
                .ok_or("origin tile resent")?;
            assert_eq!(
                tile.items.len(),
                1,
                "only the ground remains on the taken origin"
            );
            assert_eq!(items.resolve(handle), None);
        }
        // Both durable readers fail closed. No boot-overlay fallback may re-show an origin.
        for relation in ["game_map_item_mint_receipts", "game_item_ground_locations"] {
            owner.states.loop_ground.invalidate();
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "ALTER TABLE {relation} RENAME TO test_unavailable_map_source"
            )))
            .execute(&harness.pool)
            .await?;
            assert!(
                owner
                    .observe_world_map(deps.actor, &mut map, &mut items)
                    .await
                    .is_none()
            );
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "ALTER TABLE test_unavailable_map_source RENAME TO {relation}"
            )))
            .execute(&harness.pool)
            .await?;
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

async fn lose_control_while_staging_drop(
    harness: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
    payload: &[u8],
    items: &mut SessionItemView,
) -> TestResult<ItemMoveStep> {
    super::maintain_ready(owner.root).await?;
    super::ground_move_interleaving::while_receipt_staged(
        &harness.pool,
        item_move(owner, actor, command, payload, SELECTION, false, items),
        async {
            owner
                .runtime
                .lock()
                .await
                .record_control_loss(
                    actor,
                    command.game_session_id,
                    oteryn_gameplay_entities::ControlLossMark {
                        epoch: 1,
                        grace_deadline: i64::MAX,
                    },
                )
                .map_err(debug)?;
            Ok(())
        },
    )
    .await
}

async fn rollback_ground_drop_at_commit(
    harness: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
    payload: &[u8],
    items: &mut SessionItemView,
) -> TestResult {
    use crate::durability::{DurabilityRoot, with_commit_transport_loss};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    super::maintain_ready(owner.root).await?;
    let armed = Arc::new(AtomicBool::new(false));
    let mut competitor = None;
    let operation = DurabilityRoot::with_holder_owner(with_commit_transport_loss(
        Arc::clone(&armed),
        item_move(owner, actor, command, payload, SELECTION, false, items),
    ));
    let result =
        super::ground_move_interleaving::while_receipt_staged(&harness.pool, operation, async {
            // Reserve the next holder turn for a different caller so the
            // disconnected command cannot reconcile inline.
            competitor = Some(
                owner
                    .root
                    .holder_waiter()
                    .ok_or("competing holder waiter")?,
            );
            armed.store(true, Ordering::Release);
            Ok(())
        })
        .await?;
    assert_eq!(result, ItemMoveStep::IssuedUnknown);
    assert!(
        !armed.load(Ordering::Acquire),
        "the drop reached the COMMIT transport fault"
    );
    drop(competitor);
    super::maintain_ready(owner.root).await
}

async fn refuse_ground_drop_checkout(
    harness: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    command: UseCommand,
    payload: &[u8],
    items: &mut SessionItemView,
) -> TestResult {
    use crate::durability::DurabilityRoot;
    use crate::gameplay_transport::{WriteState, with_command_write};

    // Park the reservation while the root holder is checked out. Queue another owner
    // before returning it, so the subsequent work charge checkout is refused. The charge
    // itself keeps the holder for the mint-and-move it pays for.
    sqlx::raw_sql(
        "CREATE FUNCTION wait_for_drop_checkout() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN PERFORM pg_advisory_xact_lock(8040); RETURN NEW; END $$;
         CREATE TRIGGER wait_for_drop_checkout BEFORE INSERT
         ON game_map_item_mint_reservations FOR EACH ROW EXECUTE FUNCTION wait_for_drop_checkout()",
    )
    .execute(&harness.pool)
    .await?;
    let mut gate = harness.pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(8040)")
        .execute(&mut *gate)
        .await?;
    super::maintain_ready(owner.root).await?;
    let operation = DurabilityRoot::with_holder_owner(with_command_write(
        WriteState::not_issued(),
        item_move(owner, actor, command, payload, SELECTION, false, items),
    ));
    tokio::pin!(operation);
    tokio::select! {
        result = &mut operation => return Err(format!("drop finished before its reservation: {result:?}").into()),
        waiting = super::ground_move_interleaving::wait_for_drop_gate(&harness.pool, 8040) => waiting?,
    }
    assert!(matches!(
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready()),
        Err(crate::durability::DurabilityError::RootNotReady)
    ));
    let waiter = owner
        .root
        .holder_waiter()
        .ok_or("competing holder waiter")?;
    gate.commit().await?;
    let (outcome, write) = operation.await;
    assert!(matches!(outcome, ItemMoveStep::HolderBusy(_)));
    assert_eq!(
        write,
        WriteState::not_issued(),
        "refused checkout issued no MINT"
    );
    drop(waiter);
    super::maintain_ready(owner.root).await
}

/// A busy holder after a committed MINT is retried through the holder FIFO; the
/// replay resumes from the MINT receipt instead of disconnecting.
async fn busy_holder_after_mint(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    pool: &sqlx::PgPool,
    (placement_key, command): (u64, UseCommand),
    phase: AfterMint,
    moving: impl Future<Output = ItemMoveStep>,
) -> TestResult {
    use crate::durability::DurabilityRoot;
    use crate::gameplay_transport::{
        HOLDER_TICKET_REGISTERED,
        loop_move::map_pickup::{AFTER_MAP_MINT, MAP_MINT_ACK_LOST},
    };
    use std::sync::Arc;
    use tokio::sync::Notify;

    let barrier = Arc::new((Notify::new(), Notify::new()));
    let registered = Arc::new(Notify::new());
    let hook = if phase == AfterMint::BusyReceipt {
        &MAP_MINT_ACK_LOST
    } else {
        &AFTER_MAP_MINT
    };
    let moving = DurabilityRoot::with_holder_owner(HOLDER_TICKET_REGISTERED.scope(
        Arc::clone(&registered),
        hook.scope(std::cell::RefCell::new(Some(Arc::clone(&barrier))), moving),
    ));
    tokio::pin!(moving);
    tokio::select! {
        result = &mut moving => return Err(format!("pickup ended before its MINT: {result:?}").into()),
        () = barrier.0.notified() => {}
    }
    assert_eq!(mint_and_move_counts(pool).await?, (1, 0, 1));
    owner.states.loop_ground.invalidate();
    let holder = tokio::time::timeout(
        crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
        owner.root.issue_ready_semantic_pass(),
    )
    .await??;
    barrier.1.notify_one();
    tokio::select! {
        biased;
        result = &mut moving => return Err(format!(
            "pickup ended before queueing behind the holder: {result:?}"
        ).into()),
        () = registered.notified() => {}
    }
    if phase == AfterMint::BusyReceipt {
        let command = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).map_err(debug)?,
        );
        assert_eq!(
            owner.states.loop_ground.pending_origin(placement_key),
            Some(Some(command))
        );
        assert_eq!(mint_and_move_counts(pool).await?, (1, 0, 1));
    }
    drop(
        owner
            .spell_lane
            .try_acquire()
            .ok_or("map pickup waited for the holder while holding the Channel lane")?,
    );
    holder.run(|_, _| Box::pin(async { Ok(()) })).await?;
    assert!(matches!(
        moving.await,
        ItemMoveStep::Result(ItemMoveOutcome::Moved, _)
    ));
    assert_eq!(mint_and_move_counts(pool).await?, (1, 1, 0));
    Ok(())
}

async fn mint_and_move_counts(pool: &sqlx::PgPool) -> TestResult<(i64, i64, i64)> {
    let counts: (i64, i64, i64) = sqlx::query_as("SELECT (SELECT count(*) FROM game_map_item_mint_receipts), (SELECT count(*) FROM game_item_loop_move_receipts), (SELECT count(*) FROM game_item_ground_locations WHERE corpse_ref = convert_to('map-item-materialization-v1','UTF8'))").fetch_one(pool).await?;
    let custody: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM game_map_item_mint_receipts m JOIN game_item_ground_locations g USING(item_instance_id)) + (SELECT count(*) FROM game_map_item_mint_receipts m JOIN game_item_container_entries e USING(item_instance_id)) + (SELECT count(*) FROM game_map_item_mint_receipts m JOIN game_item_nested_entries n USING(item_instance_id)) + (SELECT count(*) FROM game_map_item_mint_receipts m JOIN game_item_container_slots s USING(item_instance_id))").fetch_one(pool).await?;
    assert_eq!(
        custody, counts.0,
        "each minted item has exactly one custody location"
    );
    Ok(counts)
}

async fn footprint(pool: &sqlx::PgPool) -> TestResult<Vec<i64>> {
    // Include reservations and charged work, so a refused request cannot hide a partial write.
    let row: (i64, i64, i64, i64, i64) = sqlx::query_as("SELECT (SELECT count(*) FROM game_item_instances), (SELECT count(*) FROM game_map_item_mint_reservations), (SELECT COALESCE(sum(work_units_used),0)::bigint FROM game_map_item_mint_reservations), (SELECT count(*) FROM game_map_item_mint_receipts), (SELECT count(*) FROM game_item_loop_move_receipts)").fetch_one(pool).await?;
    Ok(vec![row.0, row.1, row.2, row.3, row.4])
}

#[path = "world_reset_map_pickup_postgres_tests.rs"]
mod world_reset;
