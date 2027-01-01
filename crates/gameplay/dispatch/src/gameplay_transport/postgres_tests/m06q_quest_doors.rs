//! M06Q: a production world placement checks its durable named quest storage over USE wire.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

#[test]
fn m06q_placed_quest_door_use_wire_requires_durable_storage() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            scenario(false, false, false, DoorInterleave::None, false, None, None)
                .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "M06Q wire panic")??;
    Ok(())
}

#[test]
fn m06_close_quest_door_step_out_wire() -> TestResult {
    closing_case(false, false, DoorInterleave::None, false)
}

#[test]
fn m06_close_quest_door_step_out_moves_item_wire() -> TestResult {
    closing_case(true, false, DoorInterleave::None, false)
}

#[test]
fn m06_close_quest_door_after_lost_relocation_ack() -> TestResult {
    closing_case(true, false, DoorInterleave::LostRelocationAck, false)
}

#[test]
fn m06_close_quest_door_step_out_moves_authored_item_wire() -> TestResult {
    closing_case(false, true, DoorInterleave::None, false)
}

#[test]
fn m06_close_quest_door_step_out_rechecks_doorway_before_item_commit() -> TestResult {
    closing_case(false, true, DoorInterleave::Revision, false)
}

#[test]
fn m06_close_quest_door_step_out_moves_durable_item_during_trade() -> TestResult {
    closing_case(true, false, DoorInterleave::None, true)
}

#[test]
fn m06_close_quest_door_step_out_moves_authored_item_during_trade() -> TestResult {
    closing_case(false, true, DoorInterleave::None, true)
}

#[test]
fn m06_next_step_waits_in_holder_fifo_for_pending_door_callback() -> TestResult {
    closing_case(
        true,
        false,
        DoorInterleave::BusyHolder(DoorContention::WarmGround),
        false,
    )
}

#[test]
fn m06_holder_fifo_permit_refuses_holder_wait_on_first_poll() -> TestResult {
    closing_case(true, false, DoorInterleave::HolderWaitUnderLane, false)
}

#[test]
fn m06_holder_fifo_parks_door_after_drain_entry_control_loss() -> TestResult {
    closing_case(
        true,
        false,
        DoorInterleave::BusyHolder(DoorContention::ControlLossBeforeCallback),
        false,
    )
}

#[test]
fn m06_holder_fifo_parks_door_on_control_loss_inside_relocation() -> TestResult {
    closing_case(
        true,
        false,
        DoorInterleave::BusyHolder(DoorContention::ControlLossDuringRelocation),
        false,
    )
}

#[test]
fn autowalk_step_keeps_departed_door_relocation_after_control_loss_postgres() -> TestResult {
    closing_case(
        true,
        false,
        DoorInterleave::BusyHolder(DoorContention::AutowalkControlLossDuringRelocation),
        false,
    )
}

#[test]
fn m06_next_step_waits_for_pending_door_with_cold_ground_projection() -> TestResult {
    closing_case(
        true,
        false,
        DoorInterleave::BusyHolder(DoorContention::ColdGround),
        false,
    )
}

#[test]
fn m06_next_step_releases_lane_between_authored_door_relocations() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    closing_case(
        false,
        true,
        DoorInterleave::BusyHolder(DoorContention::BetweenAuthoredItems),
        false,
    )
}

#[test]
fn m06_next_step_queues_when_retained_trade_blocks_door_lane_entry() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    closing_case(
        true,
        false,
        DoorInterleave::BusyHolder(DoorContention::RetainedTrade),
        false,
    )
}

#[test]
fn m06_holder_fifo_door_use_releases_lane_when_departed_door_holder_is_busy() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    closing_case(
        false,
        false,
        DoorInterleave::DirectUse(DirectUse::Door),
        false,
    )
}

#[test]
fn m06_holder_fifo_deferred_door_close_spares_a_reopened_door() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    closing_case(
        false,
        false,
        DoorInterleave::DirectUse(DirectUse::DoorReopened),
        false,
    )
}

#[test]
fn m06_holder_fifo_resume_takes_over_deferred_door_close() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    closing_case(
        false,
        false,
        DoorInterleave::DirectUse(DirectUse::DoorResumed),
        false,
    )
}

#[test]
fn m06_holder_fifo_step_releases_ticket_while_boss_publication_waits() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    closing_case(false, false, DoorInterleave::BossPublication, false)
}

#[test]
fn m06_holder_fifo_special_movement_preflight_queues_behind_a_busy_holder() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    closing_case(false, false, DoorInterleave::SpecialPolicyBusy, false)
}

#[test]
fn m06_holder_fifo_quest_door_use_retries_busy_movement_policy() -> TestResult {
    closing_case(false, false, DoorInterleave::DoorUsePolicyBusy, false)
}

#[test]
fn m06_holder_fifo_inbox_observe_queues_its_lane_behind_a_busy_holder() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    closing_case(false, false, DoorInterleave::InboxLaneBusy, false)
}

#[test]
fn m06_holder_fifo_step_releases_lane_ticket_when_boss_publication_begins_in_preflight()
-> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    closing_case(
        false,
        false,
        DoorInterleave::BossPublicationInPreflight,
        false,
    )
}

#[test]
fn m06_holder_fifo_rope_climb_releases_lane_when_departed_door_holder_is_busy() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    closing_case(
        false,
        false,
        DoorInterleave::DirectUse(DirectUse::Rope),
        false,
    )
}

#[test]
fn m06_holder_fifo_rope_use_queues_whole_command_when_holder_is_busy() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    closing_case(
        false,
        false,
        DoorInterleave::DirectUse(DirectUse::RopeQueued),
        false,
    )
}

#[test]
fn m06_holder_fifo_step_queues_from_rotten_movement_when_retained_trade_is_busy() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    closing_case(
        true,
        false,
        DoorInterleave::BusyHolder(DoorContention::RetainedTradeBeforeDoor),
        false,
    )
}

#[test]
fn m06_holder_fifo_step_keeps_turn_during_retained_trade_checkout() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    closing_case(
        true,
        false,
        DoorInterleave::BusyHolder(DoorContention::TradeCheckout),
        false,
    )
}

#[derive(Clone, Copy)]
enum DirectUse {
    Door,
    /// The departed door is closed and reopened while its close waits for the holder.
    DoorReopened,
    /// The connection is lost while the close waits; a same-session resume settles it.
    DoorResumed,
    Rope,
    /// The holder is busy before the rope USE reads anything.
    RopeQueued,
}

#[derive(Clone, Copy)]
enum DoorInterleave {
    None,
    LostRelocationAck,
    Revision,
    BusyHolder(DoorContention),
    DirectUse(DirectUse),
    /// A STEP queued behind a busy holder then waits for a boss publication.
    BossPublication,
    /// A STEP took its lane-entry ticket; the boss publication begins during its
    /// detached preflight.
    BossPublicationInPreflight,
    /// The detached special-movement policy read meets a checked-out holder.
    SpecialPolicyBusy,
    DoorUsePolicyBusy,
    /// An inbox observation's lane permit meets a checked-out holder.
    InboxLaneBusy,
    HolderWaitUnderLane,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DoorContention {
    WarmGround,
    ColdGround,
    BetweenAuthoredItems,
    RetainedTrade,
    RetainedTradeBeforeDoor,
    TradeCheckout,
    ControlLossBeforeCallback,
    ControlLossDuringRelocation,
    AutowalkControlLossDuringRelocation,
}

fn closing_case(
    item: bool,
    authored: bool,
    interleave: DoorInterleave,
    with_trade: bool,
) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            scenario(true, item, authored, interleave, with_trade, None, None)
                .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "M06-CLOSE wire panic")??;
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum PlayerGroundCase {
    Move,
    Refused,
    Authored,
}

#[test]
fn m06_player_ground_move_commits_once_and_updates_observer() -> TestResult {
    player_ground_case(PlayerGroundCase::Move)
}

#[test]
fn m06_player_ground_move_far_or_missing_tile_writes_nothing() -> TestResult {
    player_ground_case(PlayerGroundCase::Refused)
}

#[test]
fn m06_player_ground_move_authored_item_materializes_once_and_replays() -> TestResult {
    player_ground_case(PlayerGroundCase::Authored)
}

fn player_ground_case(case: PlayerGroundCase) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            scenario(
                false,
                false,
                false,
                DoorInterleave::None,
                false,
                Some(case),
                None,
            )
            .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "M06 player ground move panic")??;
    Ok(())
}

struct PlacedLevelDoor {
    region: &'static [u8],
    item: &'static str,
    appearance: u64,
    requirement: u16,
    y: u16,
}

fn scenario(
    closing: bool,
    with_item: bool,
    authored: bool,
    interleave: DoorInterleave,
    with_trade: bool,
    player_case: Option<PlayerGroundCase>,
    level_door: Option<(&PlacedLevelDoor, u16)>,
) -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "m06q_quest", level_door.is_none(), false)
                .await?;
        eprintln!("START M06Q real placed-door USE wire PostgreSQL");
        let started = std::time::Instant::now();
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) = if level_door.is_some() {
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?
        } else {
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            )
        };
        deps.room = pin.qualified_room().clone();
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("index")?;
        let door = level_door.map_or("oteryn:item.tibia.i5113", |(source, _)| source.item);
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (bytes, mut pins) = crate::map::boot::tests::bundle_with_item_ids(
            (door, reference(door).ok_or("door")?.get() - 1),
            (
                "oteryn:item.tibia.i3031",
                reference("oteryn:item.tibia.i3031").ok_or("coin")?.get() - 1,
            ),
        );
        let mut data = oteryn_world_bundle::bundle::read(&bytes)?;
        if closing {
            // The shared map fixture puts a wall west of the doorway. This scenario needs
            // an exit tile so it can exercise a successful step through and off the door.
            data.sectors
                .iter_mut()
                .flat_map(|sector| &mut sector.tiles)
                .find(|tile| tile.x == 5)
                .ok_or("west exit")?
                .items
                .truncate(1);
        }
        let two_authored = matches!(
            interleave,
            DoorInterleave::BusyHolder(DoorContention::BetweenAuthoredItems)
        );
        if authored && !with_trade && !two_authored {
            // Moving off this door lands on a teleport. Cleanup still belongs to the
            // departed doorway, even though the player is no longer in pickup reach.
            data.sectors
                .iter_mut()
                .flat_map(|sector| &mut sector.tiles)
                .find(|tile| tile.x == 5)
                .and_then(|tile| tile.items.first_mut())
                .ok_or("teleport exit")?
                .attrs
                .teleport = Some((1, 0, (-7_i8).to_ne_bytes()[0]));
        }
        if authored {
            let coin = data
                .sectors
                .iter()
                .flat_map(|sector| &sector.tiles)
                .find(|tile| tile.x == 7)
                .and_then(|tile| tile.items.last())
                .ok_or("authored coin")?
                .clone();
            let items = &mut data
                .sectors
                .iter_mut()
                .flat_map(|sector| &mut sector.tiles)
                .find(|tile| tile.x == 6)
                .ok_or("doorway")?
                .items;
            if two_authored {
                items.push(coin.clone());
            }
            items.push(coin);
        }
        let entry = data
            .sectors
            .iter_mut()
            .flat_map(|s| &mut s.tiles)
            .find(|tile| tile.x == 6)
            .ok_or("door tile")?
            .items
            .get_mut(1)
            .ok_or("door entry")?;
        // Read the actual committed world placement, not a test-authored action id.
        let source_bytes = level_door.map_or(
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z14-x125-y124.b3"
            ))
            .as_slice(),
            |(source, _)| source.region,
        );
        let region = oteryn_world_bundle_compiler::b3::decode_region(
            source_bytes,
            oteryn_world_bundle::bundle::TILE_LIMITS,
            &mut oteryn_world_bundle::sector::Budget {
                tiles: 65536,
                entries: 1_000_000,
            },
        )?;
        let (x, y, appearance, action) = level_door
            .map_or((32246, 31861, 5113, 10089), |(source, x)| {
                (x, source.y, source.appearance, 1000 + source.requirement)
            });
        let placed = region
            .sectors
            .iter()
            .flat_map(|(_, _, tiles)| tiles)
            .find(|tile| tile.x == x && tile.y == y)
            .ok_or("placed door")?;
        assert_eq!(placed.house, 0);
        let palette: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/world/placements/index.json"
        )))?;
        let source = placed
            .items
            .iter()
            .find(|item| {
                item.depth == 0
                    && palette["palette"][item.palette as usize]["source_item_id"].as_u64()
                        == Some(appearance)
            })
            .ok_or("source door")?;
        assert_eq!(source.attrs.action, Some(action));
        entry.attrs = source.attrs.clone();
        if let DoorInterleave::DirectUse(direct) = interleave {
            let sector = data.sectors.first_mut().ok_or("door sector")?;
            match direct {
                DirectUse::Door | DirectUse::DoorReopened | DirectUse::DoorResumed => {
                    let mut adjacent = sector
                        .tiles
                        .iter()
                        .find(|tile| tile.x == 6)
                        .ok_or("door tile")?
                        .clone();
                    adjacent.x = 5;
                    *sector
                        .tiles
                        .iter_mut()
                        .find(|tile| tile.x == 5)
                        .ok_or("adjacent door tile")? = adjacent;
                }
                DirectUse::Rope | DirectUse::RopeQueued => {
                    let mut spot = data.manifest.palette.first().ok_or("ground")?.clone();
                    spot.key = "oteryn:terrain.tibia.i386".into();
                    spot.id = data
                        .manifest
                        .palette
                        .iter()
                        .filter(|entry| entry.family == spot.family)
                        .map(|entry| entry.id)
                        .max()
                        .ok_or("Terrain palette")?
                        + 1;
                    sector
                        .tiles
                        .iter_mut()
                        .find(|tile| tile.x == 6)
                        .ok_or("rope spot tile")?
                        .items[0]
                        .palette = u32::try_from(data.manifest.palette.len())?;
                    data.manifest.palette.push(spot);
                    let mut upstairs = sector.clone();
                    upstairs.floor = -6;
                    upstairs.tiles.retain(|tile| tile.x == 6);
                    let landing = upstairs.tiles.first_mut().ok_or("rope landing")?;
                    landing.y = 1;
                    landing.items.truncate(1);
                    landing.items[0].palette = 0;
                    data.manifest.world.floors.push(-6);
                    data.sectors.push(upstairs);
                }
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
                    x: 7,
                    y: 0,
                    floor: -7,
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
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let frame = map.frame_binding_digest(deps.admitted.world_id);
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
        let content_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            frame,
            map.map_revision_digest(),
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
                    x: 7,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        // The fixture installs the actor directly, so bind the durable lease
        // that normal admission supplies before STEP and item moves.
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
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(frame.as_slice()).execute(&harness.pool).await?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
                .ok_or("USE capabilities")?;
        let station_pos = crate::map::overlay::TilePos {
            x: 6,
            y: 0,
            floor: -7,
        };
        let mut placement = map.base().digest().to_vec();
        placement.extend_from_slice(
            &crate::map::view::placement_key(station_pos, 1)
                .ok_or("door placement")?
                .to_be_bytes(),
        );
        let target = WorldObjectTarget {
            placement,
            expected_revision: 0,
        };
        let payload =
            oteryn_protocol_oteryn::world_object::encode_use_intent(&target).map_err(debug)?;
        owner.admit_quest_session(&admitted).await;
        if let Some((source, _)) = level_door {
            owner.admit_progression_session(&mut admitted).await;
            level_gate(
                &mut owner,
                admitted,
                &authority,
                &map,
                &payload,
                source.requirement,
            )
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        let (next, result, _) =
            super::item_craft_fixtures::exchange(&owner, admitted, 1, &payload, None).await?;
        assert_eq!(result, UseDisposition::Locked);
        assert!(!map.enterable(station_pos));
        assert_eq!(
            map.facts()
                .doors()
                .revision(crate::map::boot::tests::door_key()),
            0
        );
        // Fixture seed only: production admission reloads the durable track as runtime role.
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) VALUES(encode($1,'hex')::uuid,'oteryn:quest-progress/quest/u7_2/the_queen_of_the_banshees/banshee_door','oteryn:quest.the_queen_of_the_banshees_quest',0,2)")
            .bind(id(41).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        owner.admit_quest_session(&next).await;
        let verify_trade = !closing && player_case.is_none();
        if verify_trade {
            owner
                .states
                .player_trades
                .seed_offered_for_test(
                    owner.runtime.lock().await.binding(),
                    next.game_session_id,
                    crate::foundation::GameSessionId::decode(&id(84)).map_err(debug)?,
                    id(72),
                )
                .ok_or("open trade at quest door")?;
            assert!(owner.states.player_trades.open(next.game_session_id));
        }
        // Advance the owner clock beyond the declared USE rate gate without sleeping.
        owner.clock_origin -= std::time::Duration::from_secs(1);
        let operation = super::item_craft_fixtures::exchange(&owner, next, 2, &payload, None);
        let (next, result, _) = if matches!(interleave, DoorInterleave::DoorUsePolicyBusy) {
            use crate::gameplay_transport::paced_movement::special_movement::SPECIAL_MOVEMENT_POLICY_CHECKOUT;
            use std::sync::Arc;
            use tokio::sync::Notify;

            let barrier = Arc::new((Notify::new(), Notify::new()));
            let operation = SPECIAL_MOVEMENT_POLICY_CHECKOUT
                .scope(Arc::clone(&barrier), async { Some(operation.await) });
            super::vertical_move_fixtures::queue_behind_busy_holder_then(
                &owner,
                &barrier,
                operation,
                0,
                async || {
                    assert!(owner.spell_lane.try_acquire().is_some());
                    assert!(!map.enterable(station_pos));
                    assert_eq!(
                        map.facts()
                            .doors()
                            .revision(crate::map::boot::tests::door_key()),
                        0
                    );
                    Ok(())
                },
            )
            .await?
            .ok_or("quest door USE returned no result")??
        } else {
            operation.await?
        };
        assert_eq!(result, UseDisposition::Committed);
        if verify_trade {
            assert!(!owner.states.player_trades.open(next.game_session_id));
        }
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
            },
            "quest door USE enters the doorway"
        );
        assert!(map.enterable(station_pos));
        assert_eq!(
            map.facts()
                .doors()
                .revision(crate::map::boot::tests::door_key()),
            1
        );
        if matches!(interleave, DoorInterleave::DoorUsePolicyBusy) {
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if let DoorInterleave::SpecialPolicyBusy | DoorInterleave::InboxLaneBusy = interleave {
            let inbox = matches!(interleave, DoorInterleave::InboxLaneBusy);
            queued_behind_busy_holder_read(&owner, deps.actor, fence, inbox).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if let DoorInterleave::BossPublication | DoorInterleave::BossPublicationInPreflight =
            interleave
        {
            let in_preflight = matches!(interleave, DoorInterleave::BossPublicationInPreflight);
            step_queued_behind_boss_publication(&owner, deps.actor, fence, in_preflight).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if let DoorInterleave::DirectUse(direct) = interleave {
            owner.clock_origin -= crate::gameplay_transport::map_door::WORLD_ACTION_COOLDOWN;
            direct_use_with_busy_door(
                &owner,
                &harness,
                deps.actor,
                fence,
                &map,
                station_pos,
                direct,
                next,
            )
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if matches!(interleave, DoorInterleave::HolderWaitUnderLane) {
            let holder = owner.root.issue_ready_semantic_pass().await?;
            let permit = owner.spell_lane.try_acquire().ok_or("test lane")?;
            let first = {
                let mut attempted = std::pin::pin!(owner.root.issue_ready_semantic_pass());
                std::future::poll_fn(|context| {
                    std::task::Poll::Ready(std::future::Future::poll(attempted.as_mut(), context))
                })
                .await
            };
            let std::task::Poll::Ready(checkout) = first else {
                return Err("a holder wait must not yield while the spell lane is held".into());
            };
            assert!(matches!(
                crate::gameplay_transport::CheckoutResult::classify(checkout).checkout_outcome(),
                crate::gameplay_transport::CheckoutOutcome::Busy(_)
            ));
            drop(permit);
            assert!(!crate::durability::holder_wait_forbidden());
            holder.run(|_, _| Box::pin(async { Ok(()) })).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if let Some(case) = player_case {
            use crate::gameplay_transport::{
                connection::UseCommand,
                item_move::{LoopMove, LoopMoveRefusal, LoopMoveResult, LoopTarget},
                item_view::{ItemKey, ItemViewContinuity, SessionItemView},
                world_map::{MapUpdate, MapViewSource, SessionMapView},
            };
            use oteryn_protocol_oteryn::item_view::WorldTilePosition;
            let cell = |x| WorldTilePosition { x, y: 0, floor: -7 };
            let command = |command_id| UseCommand {
                game_session_id: next.game_session_id,
                command_id,
                item_fence: Some(fence),
            };
            let item = if matches!(case, PlayerGroundCase::Authored) {
                // The real authored coin is still visible on the actor's tile.
                ItemKey::MapBase {
                    bundle_digest: map.base().digest(),
                    placement_key: crate::map::view::placement_key(
                        crate::map::overlay::TilePos {
                            x: 7,
                            y: 0,
                            floor: -7,
                        },
                        1,
                    )
                    .ok_or("authored coin placement")?,
                    reset_epoch: owner.reset_epoch,
                }
            } else {
                // Reuse the door and item-look fixture's ordinary backpack -> Ground path.
                super::item_look_fixtures::seed_main_backpack(
                    &harness,
                    &[("oteryn:item.tibia.i3031", 1)],
                )
                .await?;
                let backpack = owner
                    .root
                    .read_character_backpack(&authority, fence.character_id)
                    .await?
                    .ok_or("backpack")?;
                let item = ItemKey::Instance(
                    backpack
                        .entries
                        .first()
                        .ok_or("coin")?
                        .item
                        .item_instance_id,
                );
                assert_eq!(
                    owner
                        .move_loop_item(
                            deps.actor,
                            command(100),
                            LoopMove {
                                item,
                                count: None,
                                target: LoopTarget::Ground(cell(6)),
                                slot: None,
                            }
                        )
                        .await,
                    LoopMoveResult::Committed
                );
                item
            };
            let before = player_ground_state(&harness.pool).await?;
            match case {
                PlayerGroundCase::Move => {
                    let observer_at = oteryn_protocol_oteryn::world_spatial::ActorPosition {
                        x: 7,
                        y: 0,
                        floor: -7,
                    };
                    let mut observer = SessionMapView::default();
                    let mut observer_items =
                        SessionItemView::resume(ItemViewContinuity::default()).with_map_view();
                    let ground = crate::gameplay_transport::loop_move::loop_ground(
                        &owner,
                        map.base(),
                        Some(index),
                    )
                    .await
                    .ok_or("observer ground")?;
                    let facts = ground.facts(map.facts());
                    let source = MapViewSource {
                        overlay: ground.overlay(),
                        facts: &facts,
                        content_generation: native.source_digest(),
                        reset_epoch: 0,
                    };
                    let snapshot = observer
                        .snapshot(&mut observer_items, &source, observer_at)
                        .map_err(debug)?;
                    let header = oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(
                        &snapshot.payload,
                    )
                    .map_err(debug)?
                    .header;
                    assert_eq!(
                        owner
                            .move_loop_item(
                                deps.actor,
                                command(101),
                                LoopMove {
                                    item,
                                    count: None,
                                    target: LoopTarget::Ground(cell(7)),
                                    slot: None,
                                }
                            )
                            .await,
                        LoopMoveResult::Committed
                    );
                    let ItemKey::Instance(item_id) = item else {
                        return Err("instance required".into());
                    };
                    let ground = owner
                        .root
                        .read_item_loop_ground(owner.world_id, owner.channel_id)
                        .await?;
                    let moved = ground
                        .iter()
                        .find(|entry| entry.item.item_instance_id == item_id)
                        .ok_or("moved instance")?;
                    let expected = [
                        7_i32.to_be_bytes().as_slice(),
                        0_i32.to_be_bytes().as_slice(),
                        (-7_i16).to_be_bytes().as_slice(),
                    ]
                    .concat();
                    assert_eq!(moved.item.ground.spatial_position, expected);
                    assert_eq!(moved.item.quantity, 1);
                    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_loop_move_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=101")
                        .bind(next.game_session_id.as_bytes().as_slice()).fetch_one(&harness.pool).await?;
                    assert_eq!(receipts, 1);
                    let lines: (i64, i64) = sqlx::query_as("SELECT count(*), COALESCE(sum(quantity_after),0)::bigint FROM game_item_loop_move_lines WHERE item_instance_id=encode($1,'hex')::uuid AND from_kind=3 AND to_kind=3")
                        .bind(item_id.as_slice()).fetch_one(&harness.pool).await?;
                    assert_eq!(lines, (1, 1));
                    let after = player_ground_state(&harness.pool).await?;
                    assert_eq!(before["drops"], serde_json::json!(1));
                    assert_eq!(
                        after["drops"], before["drops"],
                        "ITEM_LOOP_CHANNEL_DROPS_MAX counts roots, not moves"
                    );
                    let ground = crate::gameplay_transport::loop_move::loop_ground(
                        &owner,
                        map.base(),
                        Some(index),
                    )
                    .await
                    .ok_or("updated observer ground")?;
                    let facts = ground.facts(map.facts());
                    let source = MapViewSource {
                        overlay: ground.overlay(),
                        facts: &facts,
                        content_generation: native.source_digest(),
                        reset_epoch: 0,
                    };
                    let Some(MapUpdate::Delta(delta)) = observer
                        .update(&mut observer_items, &source, observer_at)
                        .map_err(debug)?
                    else {
                        return Err("observer must receive ground move delta".into());
                    };
                    let delta = oteryn_protocol_oteryn::world_map::decode_world_map_delta(
                        &header,
                        &delta.payload,
                    )
                    .map_err(debug)?;
                    let from = delta
                        .tiles
                        .iter()
                        .find(|tile| tile.position.x == 6 && tile.position.y == 0)
                        .ok_or("source delta")?;
                    assert!(!from.items.iter().any(|entry| entry.appearance_id == 3031));
                    let to = delta
                        .tiles
                        .iter()
                        .find(|tile| tile.position.x == 7 && tile.position.y == 0)
                        .ok_or("destination delta")?;
                    assert_eq!(
                        to.items
                            .iter()
                            .filter(|entry| entry.appearance_id == 3031)
                            .count(),
                        2,
                        "authored coin plus moved instance"
                    );
                }
                PlayerGroundCase::Refused => {
                    // Door USE placed the actor at (6, 0). The absent cell is adjacent.
                    assert!(map.base().tile(1, 0, -7).is_some());
                    assert!(map.base().tile(6, 1, -7).is_none());
                    for (command_id, target, expected) in [
                        (101, cell(22), LoopMoveResult::TooFar),
                        (
                            102,
                            WorldTilePosition { y: 1, ..cell(6) },
                            LoopMoveResult::Refused(LoopMoveRefusal::Blocked),
                        ),
                    ] {
                        assert_eq!(
                            owner
                                .move_loop_item(
                                    deps.actor,
                                    command(command_id),
                                    LoopMove {
                                        item,
                                        count: None,
                                        target: LoopTarget::Ground(target),
                                        slot: None,
                                    }
                                )
                                .await,
                            expected
                        );
                        assert_eq!(
                            player_ground_state(&harness.pool).await?,
                            before,
                            "refusal writes nothing"
                        );
                    }
                }
                PlayerGroundCase::Authored => {
                    use crate::gameplay_transport::item_move::{ItemMoveStep, item_move};
                    use oteryn_protocol_oteryn::item_view::{
                        ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, ItemMoveSelection,
                        encode_item_move_intent_for,
                    };

                    let mut observer = SessionMapView::default();
                    let mut items =
                        SessionItemView::resume(ItemViewContinuity::default()).with_map_view();
                    let Some(MapUpdate::Snapshot(snapshot)) = owner
                        .observe_world_map(deps.actor, &mut observer, &mut items)
                        .await
                        .ok_or("authored source map")?
                        .map_err(debug)?
                    else {
                        return Err("authored source snapshot".into());
                    };
                    let header = oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(
                        &snapshot.payload,
                    )
                    .map_err(debug)?
                    .header;
                    let selection = ItemMoveSelection {
                        manual_sort: false,
                        equip_drop: false,
                        container_tree: false,
                        world_interaction: true,
                    };
                    let payload = encode_item_move_intent_for(
                        &ItemMoveIntent {
                            source: items.table().handle(&item).ok_or("authored coin handle")?,
                            destination: ItemMoveDestination::Ground(WorldTilePosition {
                                floor: 7,
                                ..cell(6)
                            }),
                        },
                        selection,
                    )
                    .map_err(debug)?;
                    assert!(matches!(
                        item_move(
                            &owner,
                            deps.actor,
                            command(101),
                            &payload,
                            selection,
                            false,
                            &mut items,
                        )
                        .await,
                        ItemMoveStep::Result(ItemMoveOutcome::Moved, _)
                    ));
                    let ItemKey::MapBase { placement_key, .. } = item else {
                        return Err("authored source identity".into());
                    };
                    let (minted, definition, quantity): (Vec<u8>, String, i64) = sqlx::query_as(
                        "SELECT uuid_send(item_instance_id),definition_production_key,quantity \
                         FROM game_map_item_mint_receipts \
                         WHERE game_session_id=encode($1,'hex')::uuid AND command_id=101 \
                         AND base_bundle_digest=$2 AND placement_key=$3::text::numeric \
                         AND reset_epoch=$4::text::numeric",
                    )
                    .bind(next.game_session_id.as_bytes().as_slice())
                    .bind(map.base().digest().as_slice())
                    .bind(placement_key.to_string())
                    .bind(owner.reset_epoch.to_string())
                    .fetch_one(&harness.pool)
                    .await?;
                    let minted: [u8; 16] = minted.try_into().map_err(|_| "minted coin identity")?;
                    assert_eq!(
                        (definition.as_str(), quantity),
                        ("oteryn:item.tibia.i3031", 1)
                    );
                    let ground = owner
                        .root
                        .read_item_loop_ground(owner.world_id, owner.channel_id)
                        .await?;
                    let moved = ground
                        .iter()
                        .find(|entry| entry.item.item_instance_id == minted)
                        .ok_or("materialized coin custody")?;
                    assert_eq!(moved.item.quantity, 1);
                    assert_eq!(
                        moved.item.ground.spatial_position,
                        [
                            6_i32.to_be_bytes().as_slice(),
                            0_i32.to_be_bytes().as_slice(),
                            (-7_i16).to_be_bytes().as_slice(),
                        ]
                        .concat()
                    );
                    let custody: i64 = sqlx::query_scalar(
                        "SELECT (SELECT count(*) FROM game_item_ground_locations WHERE item_instance_id=encode($1,'hex')::uuid) \
                         +(SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid) \
                         +(SELECT count(*) FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid) \
                         +(SELECT count(*) FROM game_item_container_slots WHERE item_instance_id=encode($1,'hex')::uuid)",
                    )
                    .bind(minted.as_slice())
                    .fetch_one(&harness.pool)
                    .await?;
                    assert_eq!(
                        custody, 1,
                        "the minted coin must have exactly one custody owner"
                    );
                    let after = player_ground_state(&harness.pool).await?;
                    assert_eq!(before["mint_receipts"], serde_json::json!([]));
                    assert_eq!(
                        after["mint_receipts"]
                            .as_array()
                            .ok_or("MINT receipts")?
                            .len(),
                        1
                    );
                    assert_eq!(
                        after["receipts"].as_array().ok_or("move receipts")?.len(),
                        1
                    );
                    assert_eq!(
                        after["items"].as_array().ok_or("minted items")?.len(),
                        before["items"].as_array().ok_or("prior items")?.len() + 1,
                    );
                    let ground = crate::gameplay_transport::loop_move::loop_ground(
                        &owner,
                        map.base(),
                        Some(index),
                    )
                    .await
                    .ok_or("materialized source overlay")?;
                    assert!(
                        ground
                            .overlay()
                            .tile(crate::map::overlay::TilePos {
                                x: 7,
                                y: 0,
                                floor: -7,
                            })
                            .is_some_and(|tile| tile.is_hidden(1)),
                        "the authored source must stay hidden"
                    );
                    for (command_id, expected) in
                        [(101, ItemMoveOutcome::Moved), (102, ItemMoveOutcome::Stale)]
                    {
                        if command_id == 102 {
                            // Inventory replay does not retire a Map handle. Publish the actual
                            // changed map before testing reuse of its removed authored source.
                            let Some(MapUpdate::Delta(delta)) = owner
                                .observe_world_map(deps.actor, &mut observer, &mut items)
                                .await
                                .ok_or("materialized source map")?
                                .map_err(debug)?
                            else {
                                return Err("materialization must publish a map delta".into());
                            };
                            let delta = oteryn_protocol_oteryn::world_map::decode_world_map_delta(
                                &header,
                                &delta.payload,
                            )
                            .map_err(debug)?;
                            let source = delta
                                .tiles
                                .iter()
                                .find(|tile| tile.position.x == 7 && tile.position.y == 0)
                                .ok_or("removed authored source delta")?;
                            assert!(!source.items.iter().any(|entry| entry.appearance_id == 3031));
                            assert!(items.table().handle(&item).is_none());
                        }
                        assert!(matches!(
                            item_move(
                                &owner, deps.actor, command(command_id), &payload,
                                selection, false, &mut items,
                            ).await,
                            ItemMoveStep::Result(actual, _) if actual == expected
                        ));
                        assert_eq!(
                            player_ground_state(&harness.pool).await?,
                            after,
                            "replay and stale-source reuse must preserve exact custody and receipts"
                        );
                    }
                }
            }
            eprintln!(
                "M06-PLAYER-GROUND EXECUTED case={case:?} duration={:.3}s",
                started.elapsed().as_secs_f64()
            );
        }
        if closing {
            use crate::gameplay_transport::{
                connection::UseCommand,
                item_move::{LoopMove, LoopMoveResult, LoopTarget},
                item_view::ItemKey,
            };
            use oteryn_protocol_oteryn::world_spatial::StepDirection;
            let item = if with_item {
                super::item_look_fixtures::seed_main_backpack(
                    &harness,
                    &[("oteryn:item.tibia.i3031", 1)],
                )
                .await?;
                let backpack = owner
                    .root
                    .read_character_backpack(&authority, fence.character_id)
                    .await?
                    .ok_or("backpack")?;
                let item = backpack
                    .entries
                    .first()
                    .ok_or("coin")?
                    .item
                    .item_instance_id;
                assert_eq!(
                    owner
                        .move_loop_item(
                            deps.actor,
                            UseCommand {
                                game_session_id: next.game_session_id,
                                command_id: 100,
                                item_fence: Some(fence)
                            },
                            LoopMove {
                                item: ItemKey::Instance(item),
                                count: None,
                                target: LoopTarget::Ground(
                                    oteryn_protocol_oteryn::item_view::WorldTilePosition {
                                        x: 6,
                                        y: 0,
                                        floor: -7
                                    }
                                ),
                                slot: None,
                            }
                        )
                        .await,
                    LoopMoveResult::Committed
                );
                Some(item)
            } else {
                None
            };
            use crate::gameplay_transport::{
                item_view::{ItemViewContinuity, SessionItemView},
                world_map::{MapUpdate, MapViewSource, SessionMapView},
            };
            let observer_at = oteryn_protocol_oteryn::world_spatial::ActorPosition {
                x: 7,
                y: 0,
                floor: -7,
            };
            let mut observer = SessionMapView::default();
            let mut observer_items =
                SessionItemView::resume(ItemViewContinuity::default()).with_map_view();
            let ground =
                crate::gameplay_transport::loop_move::loop_ground(&owner, map.base(), Some(index))
                    .await
                    .ok_or("observer ground")?;
            let facts = ground.facts(map.facts());
            let source = MapViewSource {
                overlay: ground.overlay(),
                facts: &facts,
                content_generation: native.source_digest(),
                reset_epoch: 0,
            };
            let joined = observer
                .snapshot(&mut observer_items, &source, observer_at)
                .map_err(debug)?;
            let header =
                oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(&joined.payload)
                    .map_err(debug)?
                    .header;
            assert!(map.enterable(station_pos), "occupied door remains open");
            if matches!(interleave, DoorInterleave::Revision) {
                let key = crate::map::boot::tests::door_key();
                super::ground_move_interleaving::while_receipt_staged(
                    &harness.pool,
                    step_exchange(&owner, next, 3, StepDirection::West),
                    async {
                        let _runtime = owner.runtime.lock().await;
                        assert!(matches!(
                            map.facts().doors().toggle(key, 1, false, u32::MAX, true),
                            Some(crate::map::door::DoorUse::Toggled { open: false, .. })
                        ));
                        Ok(())
                    },
                )
                .await??;
                let moves: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM game_item_loop_move_receipts")
                        .fetch_one(&harness.pool)
                        .await?;
                assert_eq!(
                    moves, 0,
                    "the step-out's item plan was invalidated by the door revision"
                );
                drop(owner);
                drop(authority);
                drop(seal);
                return harness.cleanup().await;
            }
            if let DoorInterleave::BusyHolder(contention) = interleave {
                step_behind_pending_door(&owner, deps.actor, fence, &map, station_pos, contention)
                    .await?;
            } else if with_trade {
                // Seed the open phase directly so the fixture exercises the movement owner
                // without a connection observer reconciling the fixture's mock partner.
                owner
                    .states
                    .player_trades
                    .seed_offered_for_test(
                        owner.runtime.lock().await.binding(),
                        next.game_session_id,
                        crate::foundation::GameSessionId::decode(&id(84)).map_err(debug)?,
                        id(72),
                    )
                    .ok_or("open trade before the step")?;
                let (step, _) = owner
                    .ordinary_paced_step(
                        deps.actor,
                        next.game_session_id,
                        StepDirection::West,
                        None,
                        None,
                    )
                    .await;
                assert_eq!(
                    step.disposition,
                    oteryn_protocol_oteryn::world_spatial::StepDisposition::Moved
                );
                assert!(owner.states.player_trades.open(next.game_session_id));
            } else if matches!(interleave, DoorInterleave::LostRelocationAck) {
                use crate::durability::item_loop_move::LOSE_GROUND_RELOCATION_ACK;
                let departed = LOSE_GROUND_RELOCATION_ACK
                    .scope(std::cell::Cell::new(true), async {
                        let departed = step_exchange(&owner, next, 3, StepDirection::West).await?;
                        assert!(!LOSE_GROUND_RELOCATION_ACK.with(std::cell::Cell::get));
                        Ok::<_, Box<dyn std::error::Error>>(departed)
                    })
                    .await?;
                assert!(
                    owner
                        .settle_step_publications(deps.actor, departed.game_session_id)
                        .await
                );
            } else {
                let _next = step_exchange(&owner, next, 3, StepDirection::West).await?;
            }
            if authored && !with_trade && !two_authored {
                assert_eq!(
                    owner
                        .runtime
                        .lock()
                        .await
                        .read_actor_position(deps.actor)
                        .map_err(debug)?
                        .position()
                        .x,
                    1,
                    "step-off teleport landed beyond pickup reach"
                );
            }
            assert!(!map.enterable(station_pos), "vacated quest door must close");
            assert_eq!(
                map.facts()
                    .doors()
                    .revision(crate::map::boot::tests::door_key()),
                2
            );
            let ground =
                crate::gameplay_transport::loop_move::loop_ground(&owner, map.base(), Some(index))
                    .await
                    .ok_or("updated observer ground")?;
            let facts = ground.facts(map.facts());
            let source = MapViewSource {
                overlay: ground.overlay(),
                facts: &facts,
                content_generation: native.source_digest(),
                reset_epoch: 0,
            };
            let Some(MapUpdate::Delta(delta)) = observer
                .update(&mut observer_items, &source, observer_at)
                .map_err(debug)?
            else {
                return Err("observer must receive closure delta".into());
            };
            let delta =
                oteryn_protocol_oteryn::world_map::decode_world_map_delta(&header, &delta.payload)
                    .map_err(debug)?;
            let doorway = delta
                .tiles
                .iter()
                .find(|tile| tile.position.x == 6 && tile.position.y == 0)
                .ok_or("observer doorway delta")?;
            assert!(doorway.items.iter().any(|entry| entry.appearance_id == 5113
                && matches!(
                    entry.origin,
                    oteryn_protocol_oteryn::world_map::MapOrigin::BaseOrdinal {
                        object_revision: 2,
                        ..
                    }
                )));
            if with_item || authored {
                assert!(
                    !doorway
                        .items
                        .iter()
                        .any(|entry| entry.appearance_id == 3031)
                );
                assert!(delta.tiles.iter().any(|tile| tile.position.x == 7
                    && tile.items.iter().any(|entry| entry.appearance_id == 3031)));
                let ground = owner
                    .root
                    .read_item_loop_ground(owner.world_id, owner.channel_id)
                    .await?;
                let moved = ground
                    .iter()
                    .find(|entry| {
                        item.map_or(
                            entry.item.definition.production_key == "oteryn:item.tibia.i3031",
                            |item| entry.item.item_instance_id == item,
                        )
                    })
                    .ok_or("moved coin")?;
                let item = moved.item.item_instance_id;
                let mut expected = Vec::new();
                expected.extend_from_slice(&7_i32.to_be_bytes());
                expected.extend_from_slice(&0_i32.to_be_bytes());
                expected.extend_from_slice(&(-7_i16).to_be_bytes());
                assert_eq!(moved.item.ground.spatial_position, expected);
                let relocation: (i64, i64) = sqlx::query_as("SELECT count(*), COALESCE(sum(quantity_after),0)::bigint FROM game_item_loop_move_lines WHERE item_instance_id=encode($1,'hex')::uuid AND from_kind=3 AND to_kind=3")
                    .bind(item.as_slice()).fetch_one(&harness.pool).await?;
                assert_eq!(
                    relocation,
                    (1, 1),
                    "one conserving Ground-to-Ground loop line"
                );
                if two_authored {
                    let counts: (i64, i64) = sqlx::query_as(
                        "SELECT count(DISTINCT mint.placement_key), count(*) \
                         FROM game_map_item_mint_receipts mint \
                         JOIN game_item_loop_move_lines line USING (item_instance_id) \
                         JOIN game_item_ground_locations ground USING (item_instance_id) \
                         WHERE mint.base_bundle_digest=$1 AND line.from_kind=3 AND line.to_kind=3 \
                         AND line.quantity_after=1 AND ground.spatial_position=$2",
                    )
                    .bind(map.base().digest().as_slice())
                    .bind(expected)
                    .fetch_one(&harness.pool)
                    .await?;
                    assert_eq!(
                        counts,
                        (2, 2),
                        "both authored items move durably exactly once"
                    );
                }
            }
            eprintln!(
                "M06-CLOSE EXECUTED item={with_item} authored={authored} duration={:.3}s",
                started.elapsed().as_secs_f64()
            );
        }
        eprintln!(
            "M06Q EXECUTED: placed action 10089, absent refused, durable value 0 opened; {:?}",
            started.elapsed()
        );
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "test driver keeps each busy-door scenario input explicit"
)]
async fn direct_use_with_busy_door(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    actor: crate::foundation::ExactActorRef,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    map: &crate::map::boot::BundleWorld,
    doorway: crate::map::overlay::TilePos,
    direct: DirectUse,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult {
    use crate::durability::DurabilityRoot;
    use crate::gameplay_transport::{
        COMMAND_HOLDER_WINDOW, HOLDER_TICKET_REGISTERED, connection::UseCommand, item_craft,
        item_craft::rope::ROPE_TOOL_ENTERED,
        paced_movement::special_movement::DIRECT_DOOR_GROUND_BARRIER,
    };
    use oteryn_protocol_oteryn::world_object::{MapUseTarget, UseIntent, UseTarget};
    use std::sync::Arc;
    use tokio::sync::Notify;

    let command = UseCommand {
        game_session_id: fence.game_session_id,
        command_id: 3,
        item_fence: Some(fence),
    };
    let tool = "oteryn:item.tibia.i3003";
    if matches!(direct, DirectUse::Rope | DirectUse::RopeQueued) {
        super::item_look_fixtures::seed_main_backpack(harness, &[(tool, 1)]).await?;
    }
    let barrier = Arc::new((Notify::new(), Notify::new()));
    let registered = Arc::new(Notify::new());
    let use_departure = DIRECT_DOOR_GROUND_BARRIER.scope(Arc::clone(&barrier), async {
        let index = owner
            .active_generation
            .and_then(|active| active.native_gameplay())
            .and_then(|native| native.item_index())
            .ok_or("item index")?;
        let (target_tile, ordinal) = match direct {
            DirectUse::Door | DirectUse::DoorReopened | DirectUse::DoorResumed => {
                (crate::map::overlay::TilePos { x: 5, ..doorway }, 1)
            }
            DirectUse::Rope | DirectUse::RopeQueued => (doorway, 0),
        };
        let mut placement = map.base().digest().to_vec();
        placement.extend_from_slice(
            &crate::map::view::placement_key(target_tile, ordinal)
                .ok_or("use target")?
                .to_be_bytes(),
        );
        let target = WorldObjectTarget {
            placement,
            expected_revision: 0,
        };
        let outcome = match direct {
            DirectUse::Door | DirectUse::DoorReopened | DirectUse::DoorResumed => {
                owner
                    .use_bundle_door(
                        actor,
                        command,
                        owner.bundle_map().ok_or("active map")?,
                        &target,
                    )
                    .await
            }
            DirectUse::Rope | DirectUse::RopeQueued => item_craft::dispatch(
                owner,
                actor,
                command,
                UseIntent {
                    target: UseTarget::ItemByDefinition(
                        index
                            .definition_ref("Item", tool, "definition-r1")
                            .ok_or("rope definition")?,
                    ),
                    use_with: None,
                    use_with_position: None,
                    use_with_map_item: Some(MapUseTarget::Object(target)),
                },
                None,
            )
            .await
            .ok_or("rope use")?,
        };
        Ok::<_, Box<dyn std::error::Error>>(outcome)
    });
    // The queued variant busies the holder once the USE reaches the rope handler.
    let entered = Arc::new((Notify::new(), Notify::new()));
    let use_departure = ROPE_TOOL_ENTERED.scope(
        std::cell::RefCell::new(
            matches!(direct, DirectUse::RopeQueued).then(|| Arc::clone(&entered)),
        ),
        use_departure,
    );
    let use_departure = DurabilityRoot::with_holder_owner(
        HOLDER_TICKET_REGISTERED.scope(Arc::clone(&registered), use_departure),
    );
    let mut use_departure = Box::pin(use_departure);
    if matches!(direct, DirectUse::RopeQueued) {
        tokio::select! {
            () = entered.0.notified() => {}
            result = &mut use_departure => return Err(format!(
                "USE ended before the rope handler: {:?}",
                result.map(|outcome| outcome.disposition)
            ).into()),
        }
        owner.states.loop_ground.invalidate();
        let holder = tokio::time::timeout(
            COMMAND_HOLDER_WINDOW,
            owner.root.issue_ready_semantic_pass(),
        )
        .await??;
        entered.1.notify_one();
        // Busy is retried whole through the FIFO, never turned into a refusal.
        tokio::select! {
            biased;
            result = &mut use_departure => return Err(format!(
                "rope USE ended before queueing behind the holder: {:?}",
                result.map(|outcome| outcome.disposition)
            ).into()),
            () = registered.notified() => {}
        }
        drop(
            owner
                .spell_lane
                .try_acquire()
                .ok_or("rope USE waited for the holder while holding the Channel lane")?,
        );
        barrier.1.notify_one();
        holder.run(|_, _| Box::pin(async { Ok(()) })).await?;
        let outcome = use_departure.await?;
        assert_eq!(outcome.disposition, UseDisposition::Committed);
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            MovementLocalPosition {
                x: 6,
                y: 1,
                floor: 6
            },
        );
        assert!(!map.enterable(doorway));
        return Ok(());
    }
    tokio::select! {
        () = barrier.0.notified() => {}
        result = &mut use_departure => return Err(format!(
            "USE ended before departed-door cleanup: {:?}", result.map(|outcome| outcome.disposition)
        ).into()),
    }
    assert!(owner.spell_lane.try_acquire().is_none());
    owner.states.loop_ground.invalidate();
    let holder = tokio::time::timeout(
        COMMAND_HOLDER_WINDOW,
        owner.root.issue_ready_semantic_pass(),
    )
    .await??;
    barrier.1.notify_one();
    // The committed USE records the busy close under its movement and settles it
    // after releasing the lane; it never drops the cleanup.
    tokio::select! {
        () = barrier.0.notified() => {}
        result = &mut use_departure => return Err(format!(
            "USE ended without settling its departed door: {:?}", result.map(|outcome| outcome.disposition)
        ).into()),
    }
    barrier.1.notify_one();
    tokio::select! {
        biased;
        result = &mut use_departure => return Err(format!(
            "USE ended before its door close got a holder ticket: {:?}", result.map(|outcome| outcome.disposition)
        ).into()),
        () = registered.notified() => {}
    }
    drop(
        owner
            .spell_lane
            .try_acquire()
            .ok_or("departed-door settle waited for the holder while holding the Channel lane")?,
    );
    assert!(map.enterable(doorway));
    assert!(
        owner
            .states
            .step_publications
            .contains(actor, fence.game_session_id)
    );
    let key = crate::map::boot::tests::door_key();
    if matches!(direct, DirectUse::DoorReopened) {
        // Another actor closes and reopens the doorway: a new revision the close never saw.
        let _runtime = owner.runtime.lock().await;
        let doors = map.facts().doors();
        let revision = doors.revision(key);
        for expected in [revision, revision + 1] {
            assert!(matches!(
                doors.toggle(key, expected, false, u32::MAX, true),
                Some(crate::map::door::DoorUse::Toggled { .. })
            ));
        }
        assert!(map.enterable(doorway));
    }
    if matches!(direct, DirectUse::DoorResumed) {
        // The connection drops while the close waits for the holder; the same session
        // resumes on a new transport generation and must still close the doorway.
        drop(use_departure);
        holder.run(|_, _| Box::pin(async { Ok(()) })).await?;
        assert!(map.enterable(doorway));
        let session = fence.game_session_id;
        let predecessor = owner
            .states
            .spell_states
            .lock()
            .await
            .cooldown_transport_generation(actor, session);
        let mut resumed = admitted;
        resumed.continuity.connection_generation = predecessor + 1;
        owner
            .restore_committed_resume(
                resumed,
                crate::foundation::ControlLossEpochRefV1::new(1).map_err(debug)?,
                false,
                predecessor,
            )
            .await
            .map_err(debug)?;
        assert!(owner.settle_step_publications(actor, session).await);
        assert!(
            !map.enterable(doorway),
            "the resumed session dropped its departed-door close"
        );
        assert!(!owner.states.step_publications.contains(actor, session));
        return Ok(());
    }
    // Release the queued retry's barrier before it reaches it.
    barrier.1.notify_one();
    holder.run(|_, _| Box::pin(async { Ok(()) })).await?;
    let outcome = use_departure.await?;
    assert_eq!(outcome.disposition, UseDisposition::Committed);
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        match direct {
            DirectUse::Door | DirectUse::DoorReopened | DirectUse::DoorResumed =>
                MovementLocalPosition {
                    x: 5,
                    y: 0,
                    floor: 7
                },
            DirectUse::Rope | DirectUse::RopeQueued => MovementLocalPosition {
                x: 6,
                y: 1,
                floor: 6
            },
        },
    );
    assert_eq!(
        map.enterable(doorway),
        matches!(direct, DirectUse::DoorReopened),
        "the deferred close acts on the committed doorway revision only"
    );
    assert!(
        !owner
            .states
            .step_publications
            .contains(actor, fence.game_session_id)
    );
    Ok(())
}

/// A read that holds nothing queues on the holder FIFO behind a checked-out
/// holder and finishes once it returns, instead of reading the busy holder as
/// an absent policy or lane.
async fn queued_behind_busy_holder_read(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    inbox: bool,
) -> TestResult {
    use crate::durability::DurabilityRoot;
    use crate::gameplay_transport::{COMMAND_HOLDER_WINDOW, HOLDER_TICKET_REGISTERED};
    use std::sync::Arc;
    use tokio::sync::Notify;

    let session = fence.game_session_id;
    // The policy this harness reads with a free holder; a queued read must match it.
    let baseline = if inbox {
        None
    } else {
        Some(format!(
            "{:?}",
            owner.observe_special_movement_policy(actor, session).await
        ))
    };
    let holder = tokio::time::timeout(
        COMMAND_HOLDER_WINDOW,
        owner.root.issue_ready_semantic_pass(),
    )
    .await??;
    let trade_session = if inbox {
        // A retained trade request makes the lane permit check out the holder.
        let mut trade_fence = fence;
        trade_fence.character_id = crate::domain::CharacterId::from_bytes(id(73)).map_err(debug)?;
        trade_fence.game_session_id =
            crate::foundation::GameSessionId::decode(&id(84)).map_err(debug)?;
        let binding = owner.runtime.lock().await.binding();
        owner
            .states
            .player_trades
            .retain_test_request(binding, trade_fence)?;
        Some(trade_fence.game_session_id)
    } else {
        None
    };
    let registered = Arc::new(Notify::new());
    let read = DurabilityRoot::with_holder_owner(HOLDER_TICKET_REGISTERED.scope(
        Arc::clone(&registered),
        async {
            if inbox {
                crate::gameplay_transport::loop_move::observe_container_with_house_capacity(
                    owner,
                    actor,
                    Some(fence),
                    crate::gameplay_transport::item_view::ItemKey::Inbox,
                    false,
                )
                .await
                .map(|_| String::new())
            } else {
                Some(format!(
                    "{:?}",
                    owner.observe_special_movement_policy(actor, session).await
                ))
            }
        },
    ));
    tokio::pin!(read);
    tokio::select! {
        biased;
        result = &mut read => {
            return Err(format!("the read ended before queueing behind the busy holder: {result:?}").into());
        }
        () = registered.notified() => {}
    }
    if let Some(trade_session) = trade_session {
        owner
            .states
            .player_trades
            .remove_test_request(trade_session)?;
    }
    holder.run(|_, _| Box::pin(async { Ok(()) })).await?;
    let result = tokio::time::timeout(COMMAND_HOLDER_WINDOW, read)
        .await?
        .ok_or("the queued read found nothing once the holder returned")?;
    if let Some(baseline) = baseline {
        assert_eq!(
            result, baseline,
            "the busy holder changed the observed policy"
        );
    }
    Ok(())
}

async fn step_queued_behind_boss_publication(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    in_preflight: bool,
) -> TestResult {
    use crate::durability::DurabilityRoot;
    use crate::gameplay_transport::paced_movement::STEP_PREFLIGHT_BARRIER;
    use crate::gameplay_transport::{COMMAND_HOLDER_WINDOW, HOLDER_TICKET_REGISTERED};
    use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
    use std::sync::Arc;
    use tokio::sync::Notify;

    let session = fence.game_session_id;
    let mut publication = (!in_preflight).then(|| owner.hold_source_boss_publication(session));
    let preflight = Arc::new((Notify::new(), Notify::new()));
    // A retained trade makes the STEP's lane entry meet the busy holder and queue.
    let holder = tokio::time::timeout(
        COMMAND_HOLDER_WINDOW,
        owner.root.issue_ready_semantic_pass(),
    )
    .await??;
    let mut trade_fence = fence;
    trade_fence.character_id = crate::domain::CharacterId::from_bytes(id(73)).map_err(debug)?;
    trade_fence.game_session_id =
        crate::foundation::GameSessionId::decode(&id(84)).map_err(debug)?;
    let binding = owner.runtime.lock().await.binding();
    owner
        .states
        .player_trades
        .retain_test_request(binding, trade_fence)?;
    assert!(matches!(
        owner.try_spell_lane_permit().await.checkout_outcome(),
        crate::gameplay_transport::CheckoutOutcome::Busy(_)
    ));
    let registered = Arc::new(Notify::new());
    let step = DurabilityRoot::with_holder_owner(HOLDER_TICKET_REGISTERED.scope(
        Arc::clone(&registered),
        STEP_PREFLIGHT_BARRIER.scope(
            Arc::clone(&preflight),
            owner.paced_step(actor, session, StepDirection::West),
        ),
    ));
    tokio::pin!(step);
    tokio::select! {
        biased;
        result = &mut step => return Err(format!("STEP ended before queueing behind the holder: {result:?}").into()),
        () = registered.notified() => {}
    }
    owner
        .states
        .player_trades
        .remove_test_request(trade_fence.game_session_id)?;
    holder.run(|_, _| Box::pin(async { Ok(()) })).await?;
    if in_preflight {
        // The STEP passed lane entry holding its FIFO ticket; the boss reserves now.
        tokio::select! {
            () = preflight.0.notified() => {}
            result = &mut step => return Err(format!("STEP ended before its preflight: {result:?}").into()),
        }
        publication = Some(owner.hold_source_boss_publication(session));
    }
    preflight.1.notify_one();
    // The STEP now holds the FIFO turn and finds the boss publication pending. The
    // publication needs the holder to finish: the waiting STEP must not keep a ticket.
    let publisher = tokio::time::timeout(COMMAND_HOLDER_WINDOW, async {
        tokio::select! {
            biased;
            result = &mut step => Err(format!(
                "STEP kept its holder ticket while waiting for the boss publication: {result:?}"
            )),
            pass = owner.root.issue_ready_semantic_pass() => Ok(pass),
        }
    })
    .await
    .map_err(|_| "STEP kept a holder ticket ahead of the boss publication")??
    .map_err(debug)?;
    publisher.run(|_, _| Box::pin(async { Ok(()) })).await?;
    drop(publication);
    let (outcome, _) = step.await;
    assert_eq!(outcome.disposition, StepDisposition::Moved);
    Ok(())
}

async fn step_behind_pending_door(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    map: &crate::map::boot::BundleWorld,
    doorway: crate::map::overlay::TilePos,
    contention: DoorContention,
) -> TestResult {
    use crate::durability::{DurabilityError, DurabilityRoot};
    use crate::gameplay_transport::{
        HOLDER_TICKET_REGISTERED,
        loop_move::{DOOR_RELOCATION_PROOF, map_pickup::STEP_DOOR_ITEM_MOVED},
        paced_movement::{STEP_CALLBACK_BARRIER, STEP_TRADE_CHECKOUT_BARRIER, StepCallback},
    };
    use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
    use std::sync::Arc;
    use tokio::sync::Notify;

    let session = fence.game_session_id;
    let barrier = Arc::new((Notify::new(), Notify::new()));
    let phase = if contention == DoorContention::RetainedTradeBeforeDoor {
        StepCallback::RottenMovement
    } else {
        StepCallback::Door
    };
    let relocation = Arc::new((Notify::new(), Notify::new()));
    let autowalk = contention == DoorContention::AutowalkControlLossDuringRelocation;
    let during_relocation = autowalk || contention == DoorContention::ControlLossDuringRelocation;
    let leave = async {
        let step = STEP_CALLBACK_BARRIER.scope((phase, Arc::clone(&barrier)), async {
            if autowalk {
                let expected = owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(actor)
                    .map_err(debug)?;
                Ok::<_, Box<dyn std::error::Error>>(
                    owner
                        .item_walk_step(actor, session, expected, StepDirection::West, None)
                        .await
                        .0,
                )
            } else {
                Ok(owner
                    .paced_step(actor, session, StepDirection::West)
                    .await
                    .0)
            }
        });
        if during_relocation {
            DOOR_RELOCATION_PROOF
                .scope(Arc::clone(&relocation), step)
                .await
        } else {
            step.await
        }
    };
    tokio::pin!(leave);
    tokio::select! {
        () = barrier.0.notified() => {}
        result = &mut leave => return Err(format!("STEP ended before the door callback: {result:?}").into()),
    }
    if during_relocation || contention == DoorContention::ControlLossBeforeCallback {
        if during_relocation {
            barrier.1.notify_one();
            tokio::select! {
                () = relocation.0.notified() => {}
                result = &mut leave => return Err(format!("STEP ended before the relocation proof: {result:?}").into()),
            }
        }
        owner
            .runtime
            .lock()
            .await
            .record_control_loss(
                actor,
                session,
                crate::foundation::ControlLossMark {
                    epoch: 1,
                    grace_deadline: i64::MAX,
                },
            )
            .map_err(debug)?;
        if during_relocation {
            relocation.1.notify_one();
        } else {
            barrier.1.notify_one();
        }
        assert_eq!(leave.await?.disposition, StepDisposition::Moved);
        assert!(
            map.enterable(doorway),
            "the lost session must not close the door"
        );
        assert!(owner.states.step_publications.contains(actor, session));
        owner
            .runtime
            .lock()
            .await
            .restore_control(actor, session, 1)
            .map_err(debug)?;
        assert!(owner.settle_step_publications(actor, session).await);
        assert!(!owner.states.step_publications.contains(actor, session));
        return Ok(());
    }
    let mut holder = tokio::time::timeout(
        crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
        owner.root.issue_ready_semantic_pass(),
    )
    .await??;
    // A cold Ground projection also has to release the lane before waiting for the holder.
    if contention == DoorContention::ColdGround {
        owner.states.loop_ground.invalidate();
    }
    let trade_session = if matches!(
        contention,
        DoorContention::RetainedTrade
            | DoorContention::RetainedTradeBeforeDoor
            | DoorContention::TradeCheckout
    ) {
        let mut trade_fence = fence;
        trade_fence.character_id = crate::domain::CharacterId::from_bytes(id(73)).map_err(debug)?;
        trade_fence.game_session_id =
            crate::foundation::GameSessionId::decode(&id(84)).map_err(debug)?;
        let binding = owner.runtime.lock().await.binding();
        owner
            .states
            .player_trades
            .retain_test_request(binding, trade_fence)?;
        assert!(matches!(
            owner.try_spell_lane_permit().await.checkout_outcome(),
            crate::gameplay_transport::CheckoutOutcome::Busy(_)
        ));
        if contention == DoorContention::TradeCheckout {
            retain_trade_accept(owner, trade_fence.game_session_id)?;
        }
        Some(trade_fence.game_session_id)
    } else {
        None
    };
    barrier.1.notify_one();
    assert_eq!(leave.await?.disposition, StepDisposition::Moved);
    assert!(map.enterable(doorway));
    assert!(owner.states.step_publications.contains(actor, session));

    let checkout = Arc::new((Notify::new(), Notify::new()));
    let between_items = Arc::new((Notify::new(), Notify::new()));
    let registered = Arc::new(Notify::new());
    let enter = async {
        tokio::time::timeout(
            crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
            DurabilityRoot::with_holder_owner(
                HOLDER_TICKET_REGISTERED.scope(
                    Arc::clone(&registered),
                    STEP_DOOR_ITEM_MOVED.scope(
                        std::cell::RefCell::new(
                            (contention == DoorContention::BetweenAuthoredItems)
                                .then(|| Arc::clone(&between_items)),
                        ),
                        STEP_TRADE_CHECKOUT_BARRIER.scope(
                            Arc::clone(&checkout),
                            owner.paced_step(actor, session, StepDirection::East),
                        ),
                    ),
                ),
            ),
        )
        .await
    };
    tokio::pin!(enter);
    if contention == DoorContention::BetweenAuthoredItems {
        holder.run(|_, _| Box::pin(async { Ok(()) })).await?;
        tokio::select! {
            result = &mut enter => return Err(format!("STEP ended before its first authored relocation: {result:?}").into()),
            () = between_items.0.notified() => {}
        }
        holder = tokio::time::timeout(
            crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
            owner.root.issue_ready_semantic_pass(),
        )
        .await??;
        between_items.1.notify_one();
    }
    tokio::select! {
        biased;
        result = &mut enter => return Err(format!("STEP ended before its door callback got a holder ticket: {result:?}").into()),
        () = registered.notified() => {}
    }
    assert!(owner.runtime.try_lock().is_ok());
    assert!(owner.states.spell_states.try_lock().is_ok());
    drop(
        owner
            .spell_lane
            .try_acquire()
            .ok_or("door retry retained the Channel lane")?,
    );
    assert!(map.enterable(doorway));
    if let Some(trade_session) =
        trade_session.filter(|_| contention != DoorContention::TradeCheckout)
    {
        // The synthetic retained accept exercises checkout. Its peer does not
        // have an exchange to replay once we let the STEP resume.
        owner
            .states
            .player_trades
            .remove_test_request(trade_session)?;
    }
    holder.run(|_, _| Box::pin(async { Ok(()) })).await?;
    assert!(matches!(
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass()),
        Err(DurabilityError::RootNotReady)
    ));

    if contention == DoorContention::TradeCheckout {
        tokio::select! {
            result = &mut enter => return Err(format!(
                "STEP ended before its retained trade checkout: {result:?}"
            ).into()),
            () = checkout.0.notified() => {}
        }
        assert!(owner.spell_lane.try_acquire().is_none());
        assert!(
            matches!(
                DurabilityRoot::with_holder_owner(async {
                    crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())
                })
                .await,
                Err(DurabilityError::RootNotReady)
            ),
            "a later holder caller took the queued STEP's turn during checkout"
        );
        checkout.1.notify_one();
    }

    // Walking back into the still-open quest door would move. The queued STEP
    // sees the earlier callback's closed door and is blocked by the map.
    let outcome = if contention == DoorContention::TradeCheckout {
        tokio::select! {
            biased;
            () = registered.notified() => {
                return Err("queued STEP got another holder refusal during trade checkout".into());
            }
            result = &mut enter => result?,
        }
    } else {
        enter.await?
    };
    assert_eq!(outcome.0.disposition, StepDisposition::Blocked);
    assert!(!map.enterable(doorway));
    assert!(!owner.states.step_publications.contains(actor, session));
    Ok(())
}

fn retain_trade_accept(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    first: crate::foundation::GameSessionId,
) -> TestResult {
    use crate::gameplay_transport::{
        connection::SessionContinuity,
        session_ingress::{CommandAction, SessionCommandStream},
    };
    let mut second = *first.as_bytes();
    second[15] ^= 1;
    let admitted = crate::gameplay_transport::connection::AdmittedSession {
        game_session_id: crate::foundation::GameSessionId::decode(&second).map_err(debug)?,
        world_id: owner.world_id,
        channel_id: owner.channel_id,
        runtime_actor: None,
        first_entry: FirstEntryOutcome::NotApplicable,
        controller: None,
        continuity: SessionContinuity::FRESH,
        item_fence: None,
    };
    let mut stream = SessionCommandStream::open(Some(&owner.states.command_ingress), &admitted)
        .ok_or("retained trade ingress")?;
    assert!(matches!(
        stream.begin(1, 1, 0, false),
        Ok(CommandAction::Execute)
    ));
    let first_accept = oteryn_protocol_oteryn::encode_command_result(
        1,
        1,
        1,
        oteryn_protocol_oteryn::CommandStatus::Accepted,
        &oteryn_protocol_oteryn::player_trade::ResultCode::Accepted.payload(),
    )?;
    stream
        .terminalize_with(1, &first_accept, || {})
        .ok_or("first accept")?;
    assert!(matches!(
        stream.begin(2, 1, 1, false),
        Ok(CommandAction::Execute)
    ));
    Ok(())
}

async fn step_exchange(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    command_id: u64,
    direction: oteryn_protocol_oteryn::world_spatial::StepDirection,
) -> TestResult<crate::gameplay_transport::connection::AdmittedSession> {
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use tokio::io::AsyncWriteExt;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let client_task = async {
        loop {
            let raw = super::item_look_fixtures::read_frame(&mut client).await?;
            if crate::foundation::decode_wire_envelope(&raw)?.message_type()
                == crate::foundation::MessageType::SnapshotCommit
            {
                break;
            }
        }
        let actual = oteryn_protocol_oteryn::world_spatial::encode_step_intent(direction);
        let frame = oteryn_protocol_oteryn::encode_client_command(
            1,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id,
                command_type: 1,
                payload: &actual,
            },
        )?;
        client.write_u32(u32::try_from(frame.len())?).await?;
        client.write_all(&frame).await?;
        loop {
            let raw = super::item_look_fixtures::read_frame(&mut client).await?;
            let envelope = crate::foundation::decode_wire_envelope(&raw)?;
            if envelope.message_type() == crate::foundation::MessageType::CommandResult {
                let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
                if result.command_id == command_id {
                    let disposition =
                        oteryn_protocol_oteryn::world_spatial::decode_step_result(result.payload)
                            .map_err(debug)?;
                    assert_eq!(
                        disposition,
                        oteryn_protocol_oteryn::world_spatial::StepDisposition::Moved
                    );
                    client.shutdown().await?;
                    return Ok::<_, Box<dyn std::error::Error>>((disposition, actual));
                }
            }
        }
    };
    use std::future::Future;
    use std::task::Poll;
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let mut serving = std::pin::pin!(serving);
    let mut client_task = std::pin::pin!(client_task);
    let mut end = None;
    let mut result = None;
    tokio::time::timeout(
        std::time::Duration::from_secs(30),
        std::future::poll_fn(|context| {
            if end.is_none()
                && let Poll::Ready(value) = serving.as_mut().poll(context)
            {
                end = Some(value);
            }
            if result.is_none()
                && let Poll::Ready(value) = client_task.as_mut().poll(context)
            {
                result = Some(value);
            }
            if end.is_some() && result.is_some() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        }),
    )
    .await?;
    let end = end.ok_or("server did not finish")?;
    let ConnectionEnd::AdmittedThenDisconnected(admitted) = end else {
        return Err(format!("{end:?}").into());
    };
    let (result, actual) = result.ok_or("client did not finish")??;
    let _ = (result, actual);
    Ok(admitted)
}

// Exact durable rows, not just counts: a refusal must not mutate custody or reserve a MINT.
async fn player_ground_state(pool: &sqlx::PgPool) -> Result<serde_json::Value, sqlx::Error> {
    sqlx::query_scalar("SELECT jsonb_build_object(\
        'drops',(SELECT count(*) FROM game_item_ground_locations WHERE game_item_loop_drop_ref(corpse_ref)),\
        'ground',(SELECT coalesce(jsonb_agg(to_jsonb(r) ORDER BY to_jsonb(r)::text),'[]'::jsonb) FROM game_item_ground_locations r),\
        'items',(SELECT coalesce(jsonb_agg(to_jsonb(r) ORDER BY to_jsonb(r)::text),'[]'::jsonb) FROM game_item_instances r),\
        'receipts',(SELECT coalesce(jsonb_agg(to_jsonb(r) ORDER BY to_jsonb(r)::text),'[]'::jsonb) FROM game_item_loop_move_receipts r),\
        'lines',(SELECT coalesce(jsonb_agg(to_jsonb(r) ORDER BY to_jsonb(r)::text),'[]'::jsonb) FROM game_item_loop_move_lines r),\
        'channels',(SELECT coalesce(jsonb_agg(to_jsonb(r) ORDER BY to_jsonb(r)::text),'[]'::jsonb) FROM game_item_loop_drop_channels r),\
        'mint_reservations',(SELECT coalesce(jsonb_agg(to_jsonb(r) ORDER BY to_jsonb(r)::text),'[]'::jsonb) FROM game_map_item_mint_reservations r),\
        'mint_receipts',(SELECT coalesce(jsonb_agg(to_jsonb(r) ORDER BY to_jsonb(r)::text),'[]'::jsonb) FROM game_map_item_mint_receipts r))")
        .fetch_one(pool).await
}

// Crystal door_level.lua:1070 and doors.lua:273: both source doors require level70.
#[test]
fn vampire_shield_placed_level_doors_require_seventy_over_wire() -> TestResult {
    placed_level_doors(
        "vampire_shield_level_doors",
        PlacedLevelDoor {
            region: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z14-x129-y123.b3"
            )),
            item: "oteryn:item.tibia.i5102",
            appearance: 5102,
            requirement: 70,
            y: 31684,
        },
        [33190, 33195],
    )
}

#[test]
fn medusa_shield_placed_level_doors_require_sixty_over_wire() -> TestResult {
    placed_level_doors(
        "medusa_shield_level_doors",
        PlacedLevelDoor {
            region: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z11-x129-y126.b3"
            )),
            item: "oteryn:item.tibia.i9565",
            appearance: 9565,
            requirement: 60,
            y: 32398,
        },
        [33032, 33037],
    )
}

fn placed_level_doors(case: &str, source: PlacedLevelDoor, positions: [u16; 2]) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            for x in positions {
                scenario(
                    false,
                    false,
                    false,
                    DoorInterleave::None,
                    false,
                    None,
                    Some((&source, x)),
                )
                .map_err(|e| e.to_string())?;
            }
            Ok::<(), String>(())
        })?
        .join()
        .map_err(|_| "Placed level door wire panic")??;
    eprintln!(
        "POSTGRES_CASE_COMPLETED {case} duration={:?}",
        started.elapsed()
    );
    Ok(())
}

async fn level_gate(
    owner: &mut crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    map: &crate::map::boot::BundleWorld,
    payload: &[u8],
    minimum_level: u16,
) -> TestResult {
    use crate::durability::character_progression::{
        ExperienceAwardRequest, ExperienceCommitOutcome, ExperienceRewardOccurrence,
    };
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    let formula = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.training_formula())
        .ok_or("formula")?;
    use crate::durability::character_build::{
        BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
    };
    owner
        .revision_sequencer
        .acquire(fence.character_id)
        .await
        .commit_build(
            owner.root,
            authority,
            owner.holder,
            fence,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: DurableBuildState::default(),
                after: convert_vocation(formula, &DurableBuildState::default(), "monk")
                    .map_err(debug)?,
                pruned_stance: None,
            },
            formula,
            None,
        )
        .await
        .map_err(debug)?;
    let key = crate::map::boot::tests::door_key();
    let mut opening_payload = payload.to_vec();
    let mut unqualified_route = false;
    for (command, level, expected) in [
        (1, u32::from(minimum_level) - 1, UseDisposition::Locked),
        (2, u32::from(minimum_level), UseDisposition::Committed),
    ] {
        let binding = owner
            .progression_binding(admitted.game_session_id)
            .ok_or("progression")?;
        let experience = binding
            .policy
            .thresholds
            .iter()
            .find(|t| t.level == level)
            .ok_or("threshold")?
            .minimum_experience
            .get();
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "fence")?
            .ok_or("fence")?;
        let current = owner
            .root
            .read_character_progression(authority, fence.character_id)
            .await
            .map_err(debug)?
            .ok_or("progression state")?;
        let outcome = owner
            .revision_sequencer
            .acquire(fence.character_id)
            .await
            .commit_experience(
                owner.root,
                authority,
                owner.holder,
                fence,
                ExperienceAwardRequest {
                    occurrence: ExperienceRewardOccurrence::from_bytes(id(u8::try_from(level)?))
                        .map_err(debug)?,
                    amount: oteryn_simulation_determinism::ExactI64::new(
                        experience - current.total_experience.get(),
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
        owner.states.level_refresh.mark(
            crate::gameplay_transport::level_up_live::leveled_character(&outcome),
        );
        Box::pin(owner.refresh_level_up_vitals(actor, admitted.game_session_id)).await;
        {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            assert_eq!(
                states
                    .get(&runtime, actor, admitted.game_session_id)
                    .ok_or("live facts")?
                    .character_facts()
                    .level,
                level
            );
        }

        owner.clock_origin -= std::time::Duration::from_secs(1);
        let (next, result, _) =
            super::item_craft_fixtures::exchange(owner, admitted, command, &opening_payload, None)
                .await?;
        assert_eq!(result, expected, "source level{level}");
        let doors = map.facts().doors();
        if level < u32::from(minimum_level) {
            assert_eq!(doors.revision(key), 0);
            // Model the open pose left by a qualified player while this actor is below the required level.
            assert!(matches!(
                doors.toggle(key, 0, false, u32::from(minimum_level), false),
                Some(crate::map::door::DoorUse::Toggled { open: true, .. })
            ));
            unqualified_route = owner
                .item_walk_route(
                    actor,
                    next.game_session_id,
                    crate::gameplay_transport::AutoWalkTarget::Cell(
                        oteryn_protocol_oteryn::world_spatial::ActorPosition {
                            x: 6,
                            y: 0,
                            floor: 7,
                        },
                    ),
                )
                .await
                .is_ok_and(|route| route.is_some_and(|route| !route.steps.is_empty()));
            assert!(matches!(
                doors.toggle(key, 1, false, u32::from(minimum_level), false),
                Some(crate::map::door::DoorUse::Toggled { open: false, .. })
            ));
            let mut target =
                oteryn_protocol_oteryn::world_object::decode_use_intent(payload).map_err(debug)?;
            target.expected_revision = 2;
            opening_payload =
                oteryn_protocol_oteryn::world_object::encode_use_intent(&target).map_err(debug)?;
        } else {
            assert_eq!(doors.revision(key), 3);
        }
        admitted = next;
    }
    let position = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    assert_eq!(
        (position.x, unqualified_route),
        (6, false),
        "qualified USE must enter the doorway, and auto-walk must reject the same open door below the required level"
    );
    let (next, result, _) =
        super::item_craft_fixtures::exchange(owner, admitted, 2, &opening_payload, None).await?;
    assert_eq!(result, UseDisposition::Committed);
    assert_eq!(map.facts().doors().revision(key), 3, "replay toggled twice");
    owner.clock_origin -= std::time::Duration::from_secs(1);
    let (_, result, _) =
        super::item_craft_fixtures::exchange(owner, next, 3, &opening_payload, None).await?;
    assert_eq!(result, UseDisposition::StaleState);
    assert_eq!(map.facts().doors().revision(key), 3);
    Ok(())
}
